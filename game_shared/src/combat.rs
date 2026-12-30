//! M7 shared ability model (plan D1).
//!
//! Which abilities there are and what each does is code, compiled into both the server
//! module and the client. Their numbers are rows ([`Ability`], M18.7): the file has them, and
//! the database of a running server, where they can change while people play. The client's
//! HUD still takes them from [`ABILITIES`], until the second part of M18.7.
//!
//! All times are server micros (`ctx.timestamp` lineage); helpers convert
//! from seconds.

use std::collections::BTreeMap;

use schema::Schema;

use crate::motion::{MotionConfig, MOVE_DT};
use crate::table::{CheckedTable, Mistake, Table, TableRow, TableType};
use glam::Vec3;

/// Global cooldown started by every cast.
pub const GCD_SECS: f32 = 1.0;
pub const RESPAWN_SECS: f32 = 5.0;
pub const MANA_REGEN_PER_SEC: f32 = 5.0;
pub const PLAYER_HP_MAX: f32 = 100.0;
pub const PLAYER_MANA_MAX: f32 = 100.0;
pub const NPC_HP_MAX: f32 = 50.0;
/// Projectiles that hit nothing are deleted after this long.
pub const PROJECTILE_LIFETIME_SECS: f32 = 3.0;
/// Eye height above the capsule center for LoS rays (both endpoints).
pub const EYE_OFFSET_M: f32 = 0.6;

pub fn micros(secs: f32) -> u64 {
    (secs * 1_000_000.0) as u64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AbilityId(pub u16);

pub const STRIKE: AbilityId = AbilityId(1);
pub const FIREBOLT: AbilityId = AbilityId(2);
pub const NOVA: AbilityId = AbilityId(3);
pub const HEAL: AbilityId = AbilityId(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Schema)]
pub enum AbilityKind {
    /// Instant melee hitscan on the target.
    #[default]
    Strike,
    /// Cast, then launch a simulated projectile at the target.
    Projectile,
    /// Instant AoE around the caster; `range_m` is the radius, no target.
    NovaAoe,
    /// Cast on self.
    Heal,
}

impl AbilityKind {
    /// Hostile kinds require a live, connected, non-self target.
    pub fn hostile_targeted(self) -> bool {
        matches!(self, AbilityKind::Strike | AbilityKind::Projectile)
    }

    /// The others are instant.
    pub fn has_cast_time(self) -> bool {
        matches!(self, AbilityKind::Projectile | AbilityKind::Heal)
    }
}

pub struct AbilityDef {
    pub id: AbilityId,
    /// That of its row in `data/abilities.table`.
    pub key: &'static str,
    pub name: &'static str,
    /// 0 = instant.
    pub cast_secs: f32,
    /// Per-ability cooldown; 0 = GCD-limited only.
    pub cooldown_secs: f32,
    pub mana_cost: f32,
    /// Max cast distance (3D, row-to-row); radius for `NovaAoe`.
    pub range_m: f32,
    /// Damage dealt, or hp restored for `Heal`.
    pub amount: f32,
    /// Launch speed; only meaningful for `Projectile`.
    pub projectile_speed_mps: f32,
    pub kind: AbilityKind,
}

pub const ABILITIES: &[AbilityDef] = &[
    AbilityDef {
        id: STRIKE,
        key: "strike",
        name: "Strike",
        cast_secs: 0.0,
        cooldown_secs: 0.0,
        mana_cost: 0.0,
        range_m: 3.0,
        amount: 15.0,
        projectile_speed_mps: 0.0,
        kind: AbilityKind::Strike,
    },
    AbilityDef {
        id: FIREBOLT,
        key: "firebolt",
        name: "Firebolt",
        cast_secs: 1.5,
        cooldown_secs: 0.0,
        mana_cost: 30.0,
        range_m: 25.0,
        amount: 25.0,
        // Under MotionConfig gravity (20 m/s²) the ballistic ceiling is
        // v²/g: 30 m/s reaches 45 m, comfortably past the 25 m cast range.
        projectile_speed_mps: 30.0,
        kind: AbilityKind::Projectile,
    },
    AbilityDef {
        id: NOVA,
        key: "nova",
        name: "Nova",
        cast_secs: 0.0,
        cooldown_secs: 8.0,
        mana_cost: 40.0,
        range_m: 8.0,
        amount: 15.0,
        projectile_speed_mps: 0.0,
        kind: AbilityKind::NovaAoe,
    },
    AbilityDef {
        id: HEAL,
        key: "heal",
        name: "Heal",
        cast_secs: 2.0,
        cooldown_secs: 5.0,
        mana_cost: 35.0,
        range_m: 0.0,
        amount: 30.0,
        projectile_speed_mps: 0.0,
        kind: AbilityKind::Heal,
    },
];

/// A row of `data/abilities.table`: the numbers of one ability. Which abilities there can be
/// is code ([`ability_of_key`]), since each needs its effects and its kind. One without a row
/// is taken away: nobody can cast it.
#[derive(Debug, Clone, PartialEq, Default, Schema)]
pub struct Ability {
    /// What the player reads.
    pub name: String,
    pub kind: AbilityKind,
    /// The number key that casts it.
    #[schema(range(1..=4))]
    pub slot: u8,
    /// 0 is instant.
    #[schema(range(0.0..=60.0), unit = "s")]
    pub cast_secs: f32,
    /// Of this ability alone; 0 has only the global one.
    #[schema(range(0.0..=86400.0), unit = "s")]
    pub cooldown_secs: f32,
    #[schema(range(0.0..))]
    pub mana_cost: f32,
    /// How far away the target can be; the radius for `NovaAoe`; 0 for `Heal`. The server
    /// goes through all cells in this distance.
    #[schema(range(0.0..=100.0), unit = "m")]
    pub range_m: f32,
    /// The damage, or what `Heal` gives back.
    #[schema(range(0.0..))]
    pub amount: f32,
    /// 0 for all but `Projectile`.
    #[schema(range(0.0..=200.0), unit = "m/s")]
    pub projectile_speed_mps: f32,
}

/// The ability whose row has this key. Rows in the database name it by its id.
pub fn ability_of_key(key: &str) -> Option<(AbilityId, AbilityKind)> {
    let def = ABILITIES.iter().find(|def| def.key == key)?;
    Some((def.id, def.kind))
}

impl TableRow for Ability {
    const PATH: &'static str = "data/abilities.table";

    fn check(rows: &BTreeMap<String, Self>) -> Vec<Mistake> {
        let mut mistakes = Vec::new();
        let mut slots = BTreeMap::new();
        for (key, row) in rows {
            let mut wrong = |field, message: String| {
                mistakes.push(Mistake::new(key, field, message));
            };
            match ability_of_key(key) {
                None => wrong(None, "the game has no such ability".into()),
                Some((_, kind)) if kind != row.kind => {
                    wrong(Some("kind"), format!("it is a {kind:?} in the game"));
                }
                Some(_) => {}
            }
            if let Some(other) = slots.insert(row.slot, key) {
                wrong(Some("slot"), format!("{other} is there already"));
            }
            // The server relies on these: it ends an instant cast at once, and only a
            // cast with a time can launch something or heal.
            let kind = row.kind;
            let has_speed = kind == AbilityKind::Projectile;
            let numbers = [
                (
                    "cast_secs",
                    row.cast_secs,
                    kind.has_cast_time().then_some(0.1),
                ),
                (
                    "range_m",
                    row.range_m,
                    (kind != AbilityKind::Heal).then_some(0.5),
                ),
                (
                    "projectile_speed_mps",
                    row.projectile_speed_mps,
                    has_speed.then(|| slowest_projectile(row.range_m)),
                ),
            ];
            for (field, number, least) in numbers {
                match least {
                    Some(least) if number < least => {
                        let message = format!("it has to be at least {least} for a {kind:?}");
                        wrong(Some(field), message);
                    }
                    None if number > 0.0 => {
                        wrong(Some(field), format!("it has to be 0 for a {kind:?}"));
                    }
                    _ => {}
                }
            }
        }
        mistakes
    }
}

/// The abilities of one table without a mistake, for the server and for whoever publishes
/// them.
#[derive(Debug)]
pub struct Abilities {
    pub rows: BTreeMap<String, Ability>,
    /// That of the table ([`CheckedTable::hash`]).
    pub hash: u64,
}

/// What a database that has none yet says in place of the hash. No table has this one in
/// practice, and one that had it could not be published.
pub const NO_ABILITIES: u64 = 0;

impl Abilities {
    /// Of the text of the file. The hash says nothing of a field that this program does not
    /// know, so two programs could take different tables for the same one: such a table is
    /// refused.
    pub fn read(text: &str) -> Result<Self, Vec<Mistake>> {
        let (table, mut mistakes) =
            Table::parse(text, &[TableType::of::<Ability>()]).map_err(|mistake| vec![mistake])?;
        // With the others: a name with a typo is a missing field and an unknown one.
        let unknown = table.unknown_fields();
        mistakes.extend(unknown.map(|(row, field)| Mistake::unknown(row, field)));
        if table.rows().is_empty() {
            mistakes.push(Mistake::whole(
                "a game without an ability is none to publish",
            ));
        }
        if !mistakes.is_empty() {
            return Err(mistakes);
        }
        Self::of_checked(table.checked()?)
    }

    fn of_checked(table: CheckedTable) -> Result<Self, Vec<Mistake>> {
        let rows = table.rows::<Ability>();
        let rows = rows.ok_or_else(|| vec![Mistake::whole("it is another table")])?;
        let hash = table.hash();
        Ok(Self { rows, hash })
    }

    /// Of the rows that a client gets from a server.
    pub fn of(rows: BTreeMap<String, Ability>) -> Result<Self, Vec<Mistake>> {
        Self::of_checked(Table::of(&rows).checked()?)
    }

    /// Those of the game that these do not have.
    pub fn taken_away(&self) -> impl Iterator<Item = &'static str> + '_ {
        let keys = ABILITIES.iter().map(|def| def.key);
        keys.filter(|key| !self.rows.contains_key(*key))
    }
}

/// The velocity with which a projectile starts to hit `to`: aimed above it by what it falls in
/// the time of a straight flight. It follows nobody, so a target can outrun or dodge it.
pub fn launch(from: Vec3, to: Vec3, speed: f32, gravity: f32) -> Vec3 {
    let secs = from.distance(to).max(0.001) / speed;
    let aim = to + Vec3::Z * 0.5 * gravity * secs * secs;
    (aim - from).normalize() * speed
}

/// How fast a projectile has to be to hit a target `range_m` away on level ground, in
/// whole m/s. [`launch`] aims it higher for its fall, by the time of a straight flight. A
/// slow one takes longer, and comes down before the target.
fn slowest_projectile(range_m: f32) -> f32 {
    let gravity = MotionConfig::default().gravity;
    let falls_by = |speed: f32| {
        let rise = 0.5 * gravity * range_m / (speed * speed);
        let secs = range_m * (1.0 + rise * rise).sqrt() / speed;
        // The second part is from the steps in which the server moves it.
        range_m * rise * rise * rise + 0.5 * gravity * secs * MOVE_DT
    };
    // A slower one than 10 m/s would still be in the capsule of its caster when it can
    // hit them. The eyes, where it is aimed, are 1.5 m above the lowest point of a target.
    let speeds = (10..200).map(|speed| speed as f32);
    let mut fast = speeds.filter(|speed| falls_by(*speed) < 1.0);
    fast.next().unwrap_or(200.0)
}

pub fn ability(id: AbilityId) -> Option<&'static AbilityDef> {
    ABILITIES.iter().find(|a| a.id == id)
}

/// Deterministic `AbilityCooldown` primary key — upsert-by-PK is race-free,
/// no auto_inc + scan. Allocator entity ids stay far below 2^48.
pub fn cooldown_key(entity_id: u64, ability_id: AbilityId) -> u64 {
    (entity_id << 16) | ability_id.0 as u64
}

/// Rejection reasons, ordered by the validation chain (plan D3). The server
/// maps these to its reducer error string; exploit tests assert on effects,
/// not on these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastError {
    Dead,
    UnknownAbility,
    GcdActive,
    OnCooldown,
    NotEnoughMana,
    NoTarget,
    TargetSelf,
    TargetNotFound,
    TargetDead,
    TargetOffline,
    OutOfRange,
    NoLineOfSight,
}

/// Caster-local gate: alive → GCD → cooldown → mana (cheap early-outs
/// first). `cooldown_ready_at_micros` is 0 when no cooldown row exists.
pub fn can_cast(
    mana_cost: f32,
    now_micros: u64,
    gcd_until_micros: u64,
    cooldown_ready_at_micros: u64,
    mana: f32,
    alive: bool,
) -> Result<(), CastError> {
    if !alive {
        return Err(CastError::Dead);
    }
    if now_micros < gcd_until_micros {
        return Err(CastError::GcdActive);
    }
    if now_micros < cooldown_ready_at_micros {
        return Err(CastError::OnCooldown);
    }
    if mana < mana_cost {
        return Err(CastError::NotEnoughMana);
    }
    Ok(())
}

/// Resolved view of a cast target (the caller looks up the row).
/// `connected` is `true` for NPCs and for players with a live session —
/// offline player rows persist and must not be targetable.
#[derive(Debug, Clone, Copy)]
pub struct TargetView {
    pub entity_id: u64,
    pub alive: bool,
    pub connected: bool,
}

/// Target legality per kind (plan D3). `target` is `None` when the client
/// sent no target (id 0) or the row was not found — the two are
/// distinguished by the caller passing `None` only for "no target sent";
/// a sent-but-missing target should be reported as `TargetNotFound` before
/// calling this. Range and LoS are separate, geometry-owning checks.
pub fn target_legal(
    kind: AbilityKind,
    caster_id: u64,
    target: Option<&TargetView>,
) -> Result<(), CastError> {
    match kind {
        AbilityKind::NovaAoe => Ok(()), // untargeted
        AbilityKind::Heal => match target {
            // Self-only (ruled): no target means self; naming yourself is fine.
            None => Ok(()),
            Some(t) if t.entity_id == caster_id => Ok(()),
            Some(_) => Err(CastError::TargetSelf),
        },
        AbilityKind::Strike | AbilityKind::Projectile => {
            let t = target.ok_or(CastError::NoTarget)?;
            if t.entity_id == caster_id {
                return Err(CastError::TargetSelf);
            }
            if !t.connected {
                return Err(CastError::TargetOffline);
            }
            if !t.alive {
                return Err(CastError::TargetDead);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(id: AbilityId) -> &'static AbilityDef {
        ability(id).unwrap()
    }

    #[test]
    fn roster_ids_unique_and_resolvable() {
        for (i, a) in ABILITIES.iter().enumerate() {
            assert_eq!(ability(a.id).unwrap().name, a.name);
            for b in &ABILITIES[i + 1..] {
                assert_ne!(a.id, b.id);
            }
        }
        assert!(ability(AbilityId(999)).is_none());
    }

    /// The steps are those of the server, from `complete_cast` on.
    #[test]
    fn the_slowest_and_the_fastest_projectile_hit_a_target() {
        use crate::collision::ChunkStore;
        use crate::motion::broadphase::Broadphase;
        use crate::motion::combat::{projectile_step, HitKind, Projectile, SweepOutcome};
        let cfg = MotionConfig::default();
        let (caster, target) = (1, 2);
        for range in 2..=100 {
            let range = range as f32;
            for speed in [slowest_projectile(range), 200.0] {
                let eye = Vec3::Z * EYE_OFFSET_M;
                let mut targets = Broadphase::new();
                targets.insert(caster, Vec3::ZERO);
                targets.insert(target, Vec3::X * range);
                let mut bolt = Projectile {
                    pos: eye,
                    vel: launch(eye, eye + Vec3::X * range, speed, cfg.gravity),
                };
                let mut hit = None;
                let store = ChunkStore::new();
                let steps = (PROJECTILE_LIFETIME_SECS / MOVE_DT) as u32;
                for step in 1..steps {
                    // As the server does it for two ticks.
                    let passed = (step <= 2).then_some(caster);
                    let step =
                        projectile_step(&cfg, &store, &targets, passed, bolt, cfg.gravity, MOVE_DT);
                    match step {
                        SweepOutcome::Flying(next) => bolt = next,
                        SweepOutcome::Hit(h) => {
                            hit = Some(h.kind);
                            break;
                        }
                    }
                }
                let wanted = HitKind::Entity { entity_id: target };
                assert_eq!(hit, Some(wanted), "{range} m, {speed} m/s");
            }
        }
    }

    #[test]
    fn cooldown_key_distinct_per_entity_and_ability() {
        assert_ne!(cooldown_key(1, STRIKE), cooldown_key(1, NOVA));
        assert_ne!(cooldown_key(1, STRIKE), cooldown_key(2, STRIKE));
        assert_eq!(cooldown_key(7, HEAL), cooldown_key(7, HEAL));
    }

    #[test]
    fn can_cast_validation_chain() {
        let nova = def(NOVA);
        let now = micros(100.0);
        assert_eq!(can_cast(nova.mana_cost, now, 0, 0, 50.0, true), Ok(()));
        assert_eq!(
            can_cast(nova.mana_cost, now, 0, 0, 50.0, false),
            Err(CastError::Dead)
        );
        assert_eq!(
            can_cast(nova.mana_cost, now, now + 1, 0, 50.0, true),
            Err(CastError::GcdActive)
        );
        assert_eq!(
            can_cast(nova.mana_cost, now, 0, now + 1, 50.0, true),
            Err(CastError::OnCooldown)
        );
        assert_eq!(
            can_cast(nova.mana_cost, now, 0, 0, 39.9, true),
            Err(CastError::NotEnoughMana)
        );
        // Boundary: exactly at the end times / exact mana is castable.
        assert_eq!(can_cast(nova.mana_cost, now, now, now, 40.0, true), Ok(()));
        // Chain order: dead wins over everything else.
        assert_eq!(
            can_cast(nova.mana_cost, now, now + 1, now + 1, 0.0, false),
            Err(CastError::Dead)
        );
    }

    #[test]
    fn strike_needs_live_connected_other() {
        let t = |alive, connected| TargetView {
            entity_id: 2,
            alive,
            connected,
        };
        for kind in [AbilityKind::Strike, AbilityKind::Projectile] {
            assert_eq!(target_legal(kind, 1, Some(&t(true, true))), Ok(()));
            assert_eq!(target_legal(kind, 1, None), Err(CastError::NoTarget));
            assert_eq!(
                target_legal(kind, 2, Some(&t(true, true))),
                Err(CastError::TargetSelf)
            );
            assert_eq!(
                target_legal(kind, 1, Some(&t(false, true))),
                Err(CastError::TargetDead)
            );
            assert_eq!(
                target_legal(kind, 1, Some(&t(true, false))),
                Err(CastError::TargetOffline)
            );
        }
    }

    #[test]
    fn heal_is_self_only_and_nova_untargeted() {
        let me = TargetView {
            entity_id: 1,
            alive: true,
            connected: true,
        };
        let other = TargetView {
            entity_id: 2,
            alive: true,
            connected: true,
        };
        assert_eq!(target_legal(AbilityKind::Heal, 1, None), Ok(()));
        assert_eq!(target_legal(AbilityKind::Heal, 1, Some(&me)), Ok(()));
        assert_eq!(
            target_legal(AbilityKind::Heal, 1, Some(&other)),
            Err(CastError::TargetSelf)
        );
        assert_eq!(target_legal(AbilityKind::NovaAoe, 1, None), Ok(()));
        assert_eq!(target_legal(AbilityKind::NovaAoe, 1, Some(&other)), Ok(()));
    }
}
