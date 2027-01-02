//! Projectiles: how they fly, in each zone that they come near to by itself (ADR 0006,
//! decision 9).

use game_shared::combat::{steps_flown, PROJECTILE_STEPS, STEP_MICROS};
use game_shared::motion::combat::{fly_steps, HitKind, Projectile as SimProjectile, SweepOutcome};

use crate::across::{self, Aimed, Attack, OLDEST_MICROS};
use crate::hits;
use crate::targets::{eye, live_targets, resolve_target, row_of_character};
use crate::*;

/// A neighbour hears so early of a projectile that comes near.
const WARNING_SECS: f32 = 0.2;
/// One that has hit somebody in another zone can still hit somebody here who stood so few steps
/// before them. Word of it takes about as long.
const STEPS_APART: u32 = 2;
/// Longer than any flies, so no late copy flies again.
pub const FLIGHT_KEPT_MICROS: i64 = PROJECTILE_STEPS as i64 * STEP_MICROS + OLDEST_MICROS;

/// In-flight firebolt (M7 D4): launched when the cast is done, moved in `move_tick`, gone when
/// it hits or after [`combat::PROJECTILE_STEPS`]. Clients draw it on from the last step.
/// `cell_id` is that of each step: a bolt crosses a 64 m cell in about 2 s.
#[table(accessor = projectile, public)]
pub struct Projectile {
    /// See [`crate::attacks::attack_id`].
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
/// ([`FLIGHT_KEPT_MICROS`]). If it has hit something in another zone first, it still flies to that
/// step here (`over`, and there is a [`Projectile`]). Part of an [`Attack`], see there.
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
    /// When it was where the last copy was given away, or its launch. That copy starts there.
    pub told_at_micros: i64,
    /// The zones that have it too, as far as this one knows.
    pub shared_with: Vec<u32>,
    pub over: Option<Over>,
}

#[derive(SpacetimeType, Clone, Copy)]
pub enum Damage {
    /// Whatever this ability does when it hits.
    OfAbility(u16),
    /// It comes from another zone, or went to one: what it did there then (ADR 0008,
    /// decision 17).
    Fixed(f32),
}

/// How a flight ended.
#[derive(SpacetimeType, Clone, Copy, PartialEq)]
pub struct Over {
    /// In which it hit something, or the last one.
    step: u32,
    hit_somebody: bool,
}

impl Flight {
    /// Where it is after so many steps, if nothing was in its way.
    fn at(&self, cfg: &MotionConfig, step: u32) -> SimProjectile {
        let start = SimProjectile {
            pos: Vec3::new(self.x, self.y, self.z),
            vel: Vec3::new(self.vx, self.vy, self.vz),
        };
        let (nothing, nobody) = (ChunkStore::new(), Broadphase::new());
        match fly_steps(cfg, &nothing, &nobody, None, start, 1..=step) {
            (_, SweepOutcome::Flying(at)) => at,
            (_, SweepOutcome::Hit(_)) => start,
        }
    }

    /// The row that clients see.
    fn row(&self, cfg: &MotionConfig, step: u32) -> Projectile {
        let at_micros = self.launched_at_micros + i64::from(step) * STEP_MICROS;
        projectile(self.attack, self.at(cfg, step), at_micros)
    }

    fn amount(&self, ctx: &ReducerContext) -> f32 {
        match self.damage {
            // Taken away: it does nothing any more.
            Damage::OfAbility(id) => {
                ability_now(ctx, id).map_or(0.0, |(ability, _)| ability.amount)
            }
            Damage::Fixed(amount) => amount,
        }
    }
}

/// At somebody who is there.
pub fn launch_at(
    ctx: &ReducerContext,
    cfg: &MotionConfig,
    a: &Aimed,
    damage: Damage,
    to: Vec3,
    now: i64,
) {
    let pos = eye(Vec3::new(a.x, a.y, a.z));
    let vel = launch(pos, eye(to), a.speed_mps, cfg.gravity);
    let flight = Flight {
        attack: a.attack,
        caster: a.caster,
        damage,
        x: pos.x,
        y: pos.y,
        z: pos.z,
        vx: vel.x,
        vy: vel.y,
        vz: vel.z,
        launched_at_micros: now,
        told_at_micros: now,
        shared_with: Vec::new(),
        over: None,
    };
    start(ctx, cfg, flight);
}

fn start(ctx: &ReducerContext, cfg: &MotionConfig, flight: Flight) {
    let step = steps_flown(flight.launched_at_micros, flight.told_at_micros);
    let row = flight.row(cfg, step);
    ctx.db.projectile().insert(row);
    ctx.db.flight().insert(flight);
}

pub fn anything_flies(ctx: &ReducerContext) -> bool {
    ctx.db.projectile().count() > 0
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
pub fn fly(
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
        let age = now - row.at_micros;
        let last = steps_flown(flight.launched_at_micros, row.at_micros);
        if age > OLDEST_MICROS {
            // This zone stood still, and whoever is there now was not there then. The others fly on.
            ctx.db.projectile().attack().delete(row.attack);
            continue;
        }
        // Before the steps, or a hit in one of them would be the first that others hear of it.
        if let Some(borders) = borders {
            share(ctx, &mut flight, at, borders, row.at_micros, age);
        }
        let end = flight.over.map_or(PROJECTILE_STEPS, |over| over.step);
        let due = steps_flown(flight.launched_at_micros, now).min(end);
        // It flies through those whom it has hit in another zone.
        let without = hits::hit_anybody(ctx, flight.attack)
            .then(|| live_targets(ctx, |id| hits::was_hit(ctx, flight.attack, id)));
        let targets = without.as_ref().unwrap_or(&all);
        let caster = row_of_character(ctx, flight.caster);
        match fly_steps(cfg, store, targets, caster, at, last + 1..=due) {
            (_, SweepOutcome::Flying(_)) if due == end => {
                end_flight(ctx, flight, end, false);
            }
            (_, SweepOutcome::Flying(at)) => {
                if due > last {
                    let at_micros = flight.launched_at_micros + i64::from(due) * STEP_MICROS;
                    let row = projectile(flight.attack, at, at_micros);
                    ctx.db.projectile().attack().update(row);
                    moved += 1;
                }
            }
            (step, SweepOutcome::Hit(hit)) => hit_by_flight(ctx, flight, step, hit.kind, now),
        }
    }
    moved
}

/// Gives a copy to each zone that the projectile comes near to and that has none. It was `at`
/// that place at `at_micros`, and that is `age` ago.
fn share(
    ctx: &ReducerContext,
    flight: &mut Flight,
    at: SimProjectile,
    borders: &Borders,
    at_micros: i64,
    age: i64,
) {
    let soon = WARNING_SECS + age as f32 / 1e6;
    let mut near = (borders.place).near(at.pos, OUTSIDE_M + at.vel.length() * soon);
    near.retain(|zone| !flight.shared_with.contains(zone) && handoff::answers(ctx, *zone));
    if near.is_empty() || flight.over.is_some() {
        return;
    }
    flight.told_at_micros = at_micros;
    flight.damage = Damage::Fixed(flight.amount(ctx));
    flight.shared_with.extend(near.iter().copied());
    ctx.db.flight().attack().update(flight.clone());
    for zone in near {
        across::tell(ctx, zone, Attack::Flight(flight.clone()));
    }
}

fn hit_by_flight(ctx: &ReducerContext, flight: Flight, step: u32, hit: HitKind, now: i64) {
    let is_somebody = match hit {
        HitKind::Entity { entity_id } => {
            let (attack, caster, amount) = (flight.attack, flight.caster, flight.amount(ctx));
            hits::hit(ctx, attack, caster, entity_id, amount, now, |n| {
                &mut n.bolts
            });
            true
        }
        HitKind::World { .. } => false,
    };
    end_flight(ctx, flight, step, is_somebody);
}

/// It flies no farther here.
fn end_flight(ctx: &ReducerContext, flight: Flight, step: u32, hit_somebody: bool) {
    ctx.db.projectile().attack().delete(flight.attack);
    let over = Over { step, hit_somebody };
    note_end(ctx, flight, over, None);
}

/// If several zones know of a hit the first step counts. All who have it are told of what is
/// new, but for the zone that told this one. Returns what is known now.
fn note_end(ctx: &ReducerContext, mut flight: Flight, over: Over, told_by: Option<u32>) -> Over {
    let known = flight.over.map_or(over, |known| Over {
        step: known.step.min(over.step),
        hit_somebody: known.hit_somebody || over.hit_somebody,
    });
    if flight.over == Some(known) {
        return known;
    }
    flight.over = Some(known);
    let flight = ctx.db.flight().attack().update(flight);
    // Where nothing was in its way it ends by itself everywhere.
    if known.hit_somebody || known.step < PROJECTILE_STEPS {
        for zone in &flight.shared_with {
            if Some(*zone) != told_by {
                across::tell(ctx, *zone, Attack::Flight(flight.clone()));
            }
        }
    }
    known
}

/// Another zone tells of its copy.
pub fn from_neighbour(
    ctx: &ReducerContext,
    cfg: &MotionConfig,
    theirs: Flight,
    zone: u32,
    now: i64,
) {
    let ours = ctx.db.flight().attack().find(theirs.attack);
    match (ours, theirs.over) {
        // Flies here already, or is over.
        (Some(_), None) => {}
        (Some(ours), Some(over)) => ends_elsewhere(ctx, cfg, ours, over, zone, now),
        (None, None) if across::is_late(ctx, theirs.told_at_micros, now) => {}
        (None, over) => {
            let flight = Flight {
                shared_with: vec![zone],
                ..theirs
            };
            match over {
                None => start(ctx, cfg, flight),
                Some(_) => _ = ctx.db.flight().insert(flight),
            }
        }
    }
}

/// Its next steps here may hit somebody who stood nearer.
fn ends_elsewhere(
    ctx: &ReducerContext,
    cfg: &MotionConfig,
    ours: Flight,
    over: Over,
    zone: u32,
    now: i64,
) {
    let over = note_end(ctx, ours.clone(), over, Some(zone));
    let rows = ctx.db.projectile();
    let Some(row) = rows.attack().find(ours.attack) else {
        return;
    };
    let last = steps_flown(ours.launched_at_micros, row.at_micros);
    // If word of it took long there are more steps to do, and two people far from each other
    // would be hit by one.
    let first = match over.hit_somebody {
        true => over.step.saturating_sub(STEPS_APART),
        false => 0,
    };
    // Or this zone stood still, see `fly`.
    if last >= over.step || now - row.at_micros > OLDEST_MICROS {
        rows.attack().delete(ours.attack);
    } else if last < first {
        rows.attack().update(ours.row(cfg, first));
    }
}

/// The steps that flights did in this zone since `since`, for somebody who was in no zone then.
pub fn catch_up(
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
        // One flight hits one person, and the one before may have killed them.
        if flight.over.is_some_and(|over| over.hit_somebody)
            || hits::was_hit(ctx, flight.attack, entity_id)
            || !resolve_target(ctx, entity_id).is_some_and(|t| t.view.alive)
        {
            continue;
        }
        let launched = flight.launched_at_micros;
        let row = ctx.db.projectile().attack().find(flight.attack);
        let last = match (flight.over, row) {
            (_, Some(row)) => steps_flown(launched, row.at_micros),
            (Some(over), None) => over.step,
            (None, None) => continue,
        };
        // With the one that was just done when they left.
        let first = steps_flown(launched, since).max(1);
        if first > last {
            continue;
        }
        let from = flight.at(cfg, first - 1);
        let caster = row_of_character(ctx, flight.caster);
        let flown = fly_steps(cfg, store, &target, caster, from, first..=last);
        let (step, SweepOutcome::Hit(hit)) = flown else {
            continue;
        };
        // Also if it is over already: it flew on to the ground behind them.
        if let HitKind::Entity { .. } = hit.kind {
            hit_by_flight(ctx, flight, step, hit.kind, now);
        }
    }
}

/// Of flights that ended long ago.
pub fn forget(ctx: &ReducerContext, now: i64) {
    let old: Vec<u64> = (ctx.db.flight().iter())
        .filter(|flight| now - flight.launched_at_micros > FLIGHT_KEPT_MICROS)
        .map(|flight| flight.attack)
        .collect();
    for attack in old {
        ctx.db.projectile().attack().delete(attack);
        ctx.db.flight().attack().delete(attack);
    }
}
