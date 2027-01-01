//! M5 Package 3: cache-diff replication of net entities into ECS proxies.
//!
//! The snapshot diff is the ONLY spawn/despawn authority (plan D3); row
//! callbacks upstream just mark dirty. Identity and lifecycle semantics are
//! normative in `docs/roadmap/M5-WORLD-IDENTITY-CONTRACT.md` (§2–3).

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use crate::anim_bridge::CharacterRig;
use crate::interp::InterpBuffer;
use game_shared::components::NetProxy;
use game_shared::motion::MotionConfig;
use game_shared::net::protocol::{
    ActorId, ActorRef, CoarseState, EntityKind, EntityState, NetId, WorldSnapshot,
};
use game_shared::net::schema::{derive_proxy_guid, TOMBSTONE_TTL_SECS};
use glam::{Quat, Vec3};
use hecs::World;
use rust_engine::engine::animation::graph::AnimGraphRunner;
use rust_engine::engine::ecs::components::{EntityGuid, MeshRenderer, Name, Transform};
use rust_engine::engine::ecs::hierarchy::{despawn_recursive, set_parent};
use rust_engine::engine::rendering::rendering_3d::mesh::PRIMITIVE_CUBE;

/// Marker on the local player entity bound to the client's `player` row
/// (contract §2.1: the own row is bound, never proxied).
pub struct NetLocalPlayer;

/// The character graph every net player runs — local and proxies alike, on
/// every client (ADR 0002: animation is derived, never replicated).
const CHARACTER_GRAPH: &str = "graphs/character.animgraph";

/// Attach the character visual to a net player entity: a mesh child carrying
/// the animation graph, offset so the model's feet sit under the replicated
/// capsule-center position. A child, not components on the entity itself,
/// because the per-frame net pose write owns the parent transform.
fn spawn_character_rig(world: &mut World, owner: hecs::Entity) {
    let cfg = MotionConfig::default();
    let foot_offset = cfg.capsule_half_seg + cfg.capsule_radius + cfg.skin;
    let rig = world.spawn((
        Transform::new(Vec3::new(0.0, 0.0, -foot_offset)),
        MeshRenderer {
            mesh_path: "Defeated.fbx".to_string(),
            material_paths: vec![
                "Defeated_Beta_HighLimbsGeoSG3.material".to_string(),
                "Defeated_Beta_Joints_MAT1.material".to_string(),
            ],
            ..Default::default()
        },
        Name::new("Character Rig"),
        AnimGraphRunner::new(CHARACTER_GRAPH),
        CharacterRig,
    ));
    set_parent(world, rig, owner);
    rust_engine::engine::ecs::hierarchy::mark_transform_dirty(world, rig);
}

/// The entity of everyone replication owns (proxies plus the local-player
/// binding), and the row that it shows (contract §2.1).
#[derive(Default)]
pub struct NetIndex {
    map: HashMap<ActorId, (hecs::Entity, NetId)>,
}

impl NetIndex {
    pub fn get(&self, actor: ActorId) -> Option<hecs::Entity> {
        self.map.get(&actor).map(|(entity, _)| *entity)
    }

    pub fn row(&self, actor: ActorId) -> Option<NetId> {
        self.map.get(&actor).map(|(_, row)| *row)
    }

    pub fn rows(&self) -> impl Iterator<Item = (ActorId, NetId)> + '_ {
        self.map.iter().map(|(actor, (_, row))| (*actor, *row))
    }
}

/// Client-side tombstone evidence (contract §3.2), by `(zone_id, entity_id)`: fed by
/// `TombstoneSeen` events, pruned on the server GC horizon. Kept separately from the row
/// cache so destruction + GC arriving in one pump cannot erase evidence.
#[derive(Default)]
pub struct TombstoneEvidence {
    map: HashMap<(u32, u64), (u32, Instant)>,
}

impl TombstoneEvidence {
    pub fn record(&mut self, dead: NetId, now: Instant) {
        let key = (dead.zone_id, dead.entity_id);
        let entry = self.map.entry(key).or_insert((dead.generation, now));
        // Repeated deaths keep the highest generation, latest sighting.
        entry.0 = entry.0.max(dead.generation);
        entry.1 = now;
    }

    pub fn prune(&mut self, now: Instant) {
        let ttl = Duration::from_secs(TOMBSTONE_TTL_SECS);
        self.map
            .retain(|_, (_, seen)| now.duration_since(*seen) < ttl);
    }

    /// Contract §3.2: evidence with `generation >= g` marks incarnation `g`
    /// (and everything before it) as destroyed; older evidence does not
    /// classify a newer incarnation.
    pub fn destroyed(&self, row: NetId) -> bool {
        self.map
            .get(&(row.zone_id, row.entity_id))
            .is_some_and(|(g, _)| *g >= row.generation)
    }
}

/// One decision produced by the snapshot diff. Pure data so the diff is
/// unit-testable without an ECS world.
#[derive(Debug, Clone, PartialEq)]
pub enum DiffOp {
    Spawn(EntityState),
    /// The same life, maybe in the row of another zone: a player who crossed a border
    /// stays the same entity.
    Update(EntityState),
    /// M8 D3: far-tier light proxy (no interp buffer, no combat, no HUD).
    SpawnCoarse(CoarseState),
    /// The same of a far row: feed the coarse track — or, if the proxy
    /// is currently full-tier, demote it (near→far hand-off, GUID kept).
    UpdateCoarse(CoarseState),
    Despawn {
        actor: ActorId,
        destroyed: bool,
    },
    /// Live row whose generation differs from the proxy's: despawn without
    /// effects + fresh spawn (contract §3.2).
    Replace(EntityState),
    ReplaceCoarse(CoarseState),
}

/// Merged per-entity view of the snapshot (M8 tier precedence): a full-tier
/// row always wins; a coarse row matters only when no full row is present.
#[derive(Clone, Copy)]
enum Tier<'a> {
    Full(&'a EntityState),
    Coarse(&'a CoarseState),
}

/// Diff the snapshot against the live proxy set. Rows and index entries of
/// `own` are excluded entirely — the local player is bound, not
/// proxied (contract §2.1), and handled by the caller.
pub fn diff_snapshot(
    live: &[(ActorId, NetId)],
    snapshot: &WorldSnapshot,
    evidence: &TombstoneEvidence,
) -> Vec<DiffOp> {
    let own = snapshot.own;
    let mut ops = Vec::new();

    let mut rows: HashMap<ActorId, Tier> = HashMap::new();
    for c in &snapshot.coarse {
        if Some(c.actor) != own {
            rows.insert(c.actor, Tier::Coarse(c));
        }
    }
    for s in &snapshot.entities {
        if Some(s.actor) != own {
            rows.insert(s.actor, Tier::Full(s)); // full tier wins
        }
    }

    for &(actor, row) in live {
        if Some(actor) == own {
            continue;
        }
        ops.push(match rows.remove(&actor) {
            Some(Tier::Full(s)) if s.row.generation == row.generation => DiffOp::Update(*s),
            Some(Tier::Full(s)) => DiffOp::Replace(*s),
            Some(Tier::Coarse(c)) if c.row.generation == row.generation => DiffOp::UpdateCoarse(*c),
            Some(Tier::Coarse(c)) => DiffOp::ReplaceCoarse(*c),
            None => DiffOp::Despawn {
                actor,
                destroyed: evidence.destroyed(row),
            },
        });
    }

    for (_, row) in rows {
        ops.push(match row {
            Tier::Full(s) => DiffOp::Spawn(*s),
            Tier::Coarse(c) => DiffOp::SpawnCoarse(*c),
        });
    }
    ops
}

/// Latest-value combat state of a proxy (M7 D2): never interpolated, guarded
/// by sample time so a reordered stale sample can't resurrect hp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatState {
    pub hp: f32,
    pub hp_max: f32,
    pub alive: bool,
    server_time_us: u64,
}

/// Far-tier motion (M8 D3): coarse samples arrive ~1 Hz, so no
/// `InterpBuffer` — lerp from the rendered position toward the newest sample
/// over the two samples' timestamp gap, on the local wall clock (reads as
/// slow drift at distance; no server-clock coupling).
struct CoarseTrack {
    from: [f32; 3],
    to: [f32; 3],
    duration: Duration,
    since: Instant,
    last_time_us: u64,
    yaw: f32,
}

impl CoarseTrack {
    fn new(pos: [f32; 3], time_us: u64) -> Self {
        Self {
            from: pos,
            to: pos,
            duration: Duration::ZERO,
            since: Instant::now(),
            last_time_us: time_us,
            yaw: 0.0,
        }
    }

    fn push(&mut self, pos: [f32; 3], time_us: u64) {
        if time_us <= self.last_time_us {
            return; // stale/duplicate sample
        }
        let now = Instant::now();
        let cur = self.eval(now).0;
        let gap_us = (time_us - self.last_time_us).clamp(100_000, 2_000_000);
        let (dx, dy) = (pos[0] - cur[0], pos[1] - cur[1]);
        if dx * dx + dy * dy > 1e-4 {
            self.yaw = dy.atan2(dx);
        }
        self.from = cur;
        self.to = pos;
        self.duration = Duration::from_micros(gap_us);
        self.since = now;
        self.last_time_us = time_us;
    }

    fn eval(&self, now: Instant) -> ([f32; 3], f32) {
        if self.duration.is_zero() {
            return (self.to, self.yaw);
        }
        let f =
            (now.duration_since(self.since).as_secs_f32() / self.duration.as_secs_f32()).min(1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * f;
        (
            [
                lerp(self.from[0], self.to[0]),
                lerp(self.from[1], self.to[1]),
                lerp(self.from[2], self.to[2]),
            ],
            self.yaw,
        )
    }
}

/// Replication state: owns every proxy, its interpolation buffer, and the
/// local-player binding.
#[derive(Default)]
pub struct Replication {
    pub index: NetIndex,
    pub evidence: TombstoneEvidence,
    local_player: Option<hecs::Entity>,
    own: Option<ActorId>,
    buffers: HashMap<ActorId, InterpBuffer>,
    combat: HashMap<ActorId, CombatState>,
    /// Far-tier proxies (M8 D3): disjoint from `buffers`, so coarse proxies
    /// are excluded from targeting and HUD for free.
    coarse: HashMap<ActorId, CoarseTrack>,
}

impl Replication {
    pub fn record_tombstone(&mut self, dead: NetId) {
        self.evidence.record(dead, Instant::now());
    }

    /// Queue an authoritative sample for interpolation (plan D6). Own-row
    /// samples are ignored (the local entity is client-driven in M5), as are
    /// samples of a row that the diff doesn't show (snapshots are
    /// always emitted before samples).
    pub fn push_sample(&mut self, s: &EntityState) {
        if Some(s.actor) == self.own || self.index.row(s.actor) != Some(s.row) {
            return;
        }
        if let Some(buf) = self.buffers.get_mut(&s.actor) {
            buf.push(s.server_time_us, s.pos, s.yaw);
            self.push_combat(s);
        }
    }

    /// Latest-value overwrite; older samples never regress it. Of two with the
    /// same time the later delivery counts: hp changes without a step.
    fn push_combat(&mut self, s: &EntityState) {
        let next = CombatState {
            hp: s.hp,
            hp_max: s.hp_max,
            alive: s.alive,
            server_time_us: s.server_time_us,
        };
        let slot = self.combat.entry(s.actor).or_insert(next);
        if s.server_time_us >= slot.server_time_us {
            *slot = next;
        }
    }

    /// The row that shows this life of somebody, if one does.
    pub fn row(&self, actor: ActorRef) -> Option<NetId> {
        let row = self.index.row(actor.id)?;
        (row.generation == actor.generation).then_some(row)
    }

    /// Latest known combat state of a live proxy incarnation (M7 HUD target
    /// frame; the anim bridge derives remote death from it).
    pub fn combat_state(&self, actor: ActorRef) -> Option<&CombatState> {
        self.row(actor)?;
        self.combat.get(&actor.id)
    }

    /// Alive proxies with a known position (M7 D6 Tab targeting). The own
    /// row is never in `buffers`, so the local player is excluded for free.
    pub fn targetables(&self) -> Vec<(ActorRef, [f32; 3])> {
        self.buffers
            .iter()
            .filter_map(|(&id, buf)| {
                let generation = self.index.row(id)?.generation;
                let alive = self.combat.get(&id).is_none_or(|c| c.alive);
                let (pos, _) = buf.latest()?;
                alive.then_some((ActorRef { id, generation }, pos))
            })
            .collect()
    }

    /// Write interpolated transforms for every proxy, each evaluated at
    /// the time in its zone minus its kind's interpolation delay. Where `now_in` knows
    /// none (clock not yet synced) it snaps to the newest sample instead.
    pub fn interpolate(&mut self, world: &mut World, now_in: impl Fn(u32) -> Option<u64>) {
        let mut times = BTreeMap::new();
        for (actor, buf) in &mut self.buffers {
            let Some((entity, row)) = self.index.map.get(actor).copied() else {
                continue;
            };
            let evaluated = match *times
                .entry(row.zone_id)
                .or_insert_with(|| now_in(row.zone_id))
            {
                Some(t) => {
                    buf.sample(t.saturating_sub(crate::interp::interp_delay_us(actor.kind())))
                }
                None => buf.snap(),
            };
            if let Some((pos, yaw)) = evaluated {
                write_pose(world, entity, pos, yaw);
            }
        }
        // Far-tier drift (M8 D3): wall-clock lerp, no server time base.
        let now = Instant::now();
        for (actor, track) in &self.coarse {
            if let Some(entity) = self.index.get(*actor) {
                let (pos, yaw) = track.eval(now);
                write_pose(world, entity, pos, yaw);
            }
        }
    }

    /// Write the predicted pose onto the bound local player (M6 D4: the
    /// local entity is prediction-driven; snapshots never touch it).
    pub fn set_local_pose(&self, world: &mut World, pos: [f32; 3], yaw: f32) {
        if let Some(entity) = self.local_player {
            write_pose(world, entity, pos, yaw);
        }
    }

    pub fn apply_snapshot(&mut self, world: &mut World, snapshot: &WorldSnapshot) {
        self.evidence.prune(Instant::now());
        self.bind_local_player(world, snapshot);

        let live: Vec<_> = self.index.rows().collect();
        for op in diff_snapshot(&live, snapshot, &self.evidence) {
            match op {
                DiffOp::Spawn(s) => self.spawn_proxy(world, &s),
                DiffOp::Update(s) => self.update_proxy(world, &s),
                DiffOp::SpawnCoarse(c) => self.spawn_coarse_proxy(world, &c),
                DiffOp::UpdateCoarse(c) => self.update_coarse_proxy(world, &c),
                DiffOp::Despawn { actor, destroyed } => {
                    self.remove_proxy(world, actor);
                    let kind = if destroyed {
                        "destroyed"
                    } else {
                        "out of scope"
                    };
                    println!("net: despawn {actor} ({kind})");
                }
                DiffOp::Replace(state) => {
                    self.remove_proxy(world, state.actor);
                    self.spawn_proxy(world, &state);
                }
                DiffOp::ReplaceCoarse(state) => {
                    self.remove_proxy(world, state.actor);
                    self.spawn_coarse_proxy(world, &state);
                }
            }
        }
    }

    /// The pose that is shown.
    fn pose(&self, world: &World, actor: ActorId) -> Option<([f32; 3], f32)> {
        let entity = self.index.get(actor)?;
        let t = world.get::<&Transform>(entity).ok()?;
        let yaw = 2.0 * t.rotation.z.atan2(t.rotation.w);
        Some((t.position.to_array(), yaw))
    }

    /// The index shows this row of an actor from now on. Whether it did already.
    fn show_row(&mut self, actor: ActorId, row: NetId) -> bool {
        let Some((_, shown)) = self.index.map.get_mut(&actor) else {
            return false;
        };
        std::mem::replace(shown, row) == row
    }

    /// Motion flows through the interpolation buffer, which drops states that also arrived
    /// as `StateUpdate` events. From a far row, or that of another zone, a proxy walks on
    /// from where it is shown, by the clock of its new row (same entity, same GUID).
    fn update_proxy(&mut self, world: &World, s: &EntityState) {
        let same_row = self.show_row(s.actor, s.row);
        if same_row && !self.coarse.contains_key(&s.actor) {
            self.push_sample(s);
            return;
        }
        let pose = self.pose(world, s.actor).unwrap_or((s.pos, s.yaw));
        self.coarse.remove(&s.actor);
        self.combat.remove(&s.actor);
        let mut buf = InterpBuffer::walking_on(pose);
        buf.push(s.server_time_us, s.pos, s.yaw);
        self.buffers.insert(s.actor, buf);
        self.push_combat(s);
    }

    /// The same for a far row, which drops what only a full one has.
    fn update_coarse_proxy(&mut self, world: &World, c: &CoarseState) {
        let same_row = self.show_row(c.actor, c.row);
        if let Some(track) = self.coarse.get_mut(&c.actor).filter(|_| same_row) {
            track.push(c.pos, c.server_time_us);
            return;
        }
        let (pos, yaw) = self.pose(world, c.actor).unwrap_or((c.pos, 0.0));
        self.buffers.remove(&c.actor);
        self.combat.remove(&c.actor);
        let mut track = CoarseTrack::new(pos, 0);
        track.yaw = yaw;
        track.push(c.pos, c.server_time_us.max(1));
        self.coarse.insert(c.actor, track);
    }

    fn remove_proxy(&mut self, world: &mut World, actor: ActorId) {
        self.buffers.remove(&actor);
        self.combat.remove(&actor);
        self.coarse.remove(&actor);
        if let Some((e, _)) = self.index.map.remove(&actor) {
            despawn_recursive(world, e);
        }
    }

    /// Contract §2.1: the own row is bound to the local player entity —
    /// created on first sight here (the scene has none) — and registered in
    /// `NetIndex` so generation rules apply uniformly. Never a proxy.
    fn bind_local_player(&mut self, world: &mut World, snapshot: &WorldSnapshot) {
        let Some(state) = snapshot.own_state() else {
            return;
        };
        let own = state.actor;
        self.own = Some(own);

        match self.local_player {
            None => {
                let entity = world.spawn((
                    transform_from(state),
                    Name::new("Local Player (net)"),
                    EntityGuid(derive_proxy_guid(shown(own, state.row))),
                    NetLocalPlayer,
                ));
                spawn_character_rig(world, entity);
                self.index.map.insert(own, (entity, state.row));
                self.local_player = Some(entity);
                println!(
                    "net: local player bound to entity {} ({own})",
                    state.row.entity_id
                );
            }
            Some(entity) => {
                // The entity is client-driven (trust-the-client): routine
                // snapshots must NOT touch it, and the row of another zone
                // neither. Only a generation bump (respawn) snaps.
                let before = self.index.row(own).map(|row| row.generation);
                self.index.map.insert(own, (entity, state.row));
                if before != Some(state.row.generation) {
                    let guid = derive_proxy_guid(shown(own, state.row));
                    let _ = world.insert_one(entity, EntityGuid(guid));
                    write_pose(world, entity, state.pos, state.yaw);
                }
            }
        }
    }

    fn spawn_proxy(&mut self, world: &mut World, s: &EntityState) {
        let proxy = shown(s.actor, s.row);
        let entity = world.spawn((
            transform_from(s),
            Name::new(format!("Net {}", s.actor)),
            EntityGuid(derive_proxy_guid(proxy)),
            NetProxy(proxy),
        ));
        attach_proxy_visual(world, entity, s.actor.kind());
        self.index.map.insert(s.actor, (entity, s.row));
        // Spawn pose is the first sample, so interpolation starts anchored.
        let mut buf = InterpBuffer::default();
        buf.push(s.server_time_us, s.pos, s.yaw);
        self.buffers.insert(s.actor, buf);
        self.push_combat(s);
        println!("net: spawn {} gen {}", s.actor, s.row.generation);
    }

    /// M8 D3: far-tier light proxy — same visual and GUID scheme as a full
    /// proxy (tier hand-offs keep the entity), but no interp buffer and no
    /// combat state, so it is untargetable and HUD-invisible by construction.
    fn spawn_coarse_proxy(&mut self, world: &mut World, c: &CoarseState) {
        let proxy = shown(c.actor, c.row);
        let entity = world.spawn((
            Transform::new(Vec3::new(c.pos[0], c.pos[1], c.pos[2])),
            Name::new(format!("Net {} (far)", c.actor)),
            EntityGuid(derive_proxy_guid(proxy)),
            NetProxy(proxy),
        ));
        attach_proxy_visual(world, entity, c.actor.kind());
        self.index.map.insert(c.actor, (entity, c.row));
        let track = CoarseTrack::new(c.pos, c.server_time_us);
        self.coarse.insert(c.actor, track);
        println!("net: spawn {} gen {} (far)", c.actor, c.row.generation);
    }
}

/// The life of `id` that `row` shows.
fn shown(id: ActorId, row: NetId) -> ActorRef {
    ActorRef {
        id,
        generation: row.generation,
    }
}

/// A player proxy gets the animated character rig (both tiers — hand-offs
/// keep the entity, so the visual must not depend on tier); an NPC stays the
/// M5 cube.
fn attach_proxy_visual(world: &mut World, entity: hecs::Entity, kind: EntityKind) {
    match kind {
        EntityKind::Player => spawn_character_rig(world, entity),
        EntityKind::Npc => {
            let _ = world.insert_one(
                entity,
                MeshRenderer {
                    mesh_path: PRIMITIVE_CUBE.to_string(),
                    ..Default::default()
                },
            );
        }
    }
}

fn transform_from(s: &EntityState) -> Transform {
    Transform::new(Vec3::new(s.pos[0], s.pos[1], s.pos[2]))
        .with_rotation(Quat::from_axis_angle(Vec3::Z, s.yaw))
}

fn write_pose(world: &mut World, entity: hecs::Entity, pos: [f32; 3], yaw: f32) {
    if let Ok(mut t) = world.get::<&mut Transform>(entity) {
        t.position = Vec3::new(pos[0], pos[1], pos[2]);
        t.rotation = Quat::from_axis_angle(Vec3::Z, yaw);
    } else {
        return;
    }
    // The render matrix is cached; incremental propagation only refreshes
    // entities tagged dirty.
    rust_engine::engine::ecs::hierarchy::mark_transform_dirty(world, entity);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn npc(entity_id: u64) -> ActorId {
        ActorId::Npc {
            zone_id: 0,
            entity_id,
        }
    }

    fn row(entity_id: u64, generation: u32) -> NetId {
        NetId {
            zone_id: 0,
            entity_id,
            generation,
        }
    }

    fn state(entity_id: u64, generation: u32) -> EntityState {
        EntityState {
            row: row(entity_id, generation),
            actor: npc(entity_id),
            pos: [1.0, 2.0, 3.0],
            yaw: 0.5,
            cell_id: 0,
            hp: 50.0,
            hp_max: 50.0,
            alive: true,
            server_time_us: 42,
        }
    }

    fn coarse(entity_id: u64, generation: u32) -> CoarseState {
        CoarseState {
            row: row(entity_id, generation),
            actor: npc(entity_id),
            pos: [4.0, 5.0, 6.0],
            server_time_us: 42,
        }
    }

    fn snap(entities: Vec<EntityState>, own: Option<ActorId>) -> WorldSnapshot {
        WorldSnapshot {
            entities,
            coarse: vec![],
            own,
        }
    }

    fn snap_tiers(
        entities: Vec<EntityState>,
        coarse: Vec<CoarseState>,
        own: Option<ActorId>,
    ) -> WorldSnapshot {
        WorldSnapshot {
            entities,
            coarse,
            own,
        }
    }

    #[test]
    fn spawns_new_rows_updates_live_ones() {
        let ev = TombstoneEvidence::default();
        let ops = diff_snapshot(
            &[(npc(1), row(1, 1))],
            &snap(vec![state(1, 1), state(2, 1)], None),
            &ev,
        );
        assert!(ops.contains(&DiffOp::Update(state(1, 1))));
        assert!(ops.contains(&DiffOp::Spawn(state(2, 1))));
        assert_eq!(ops.len(), 2);
    }

    #[test]
    fn identical_snapshot_is_idempotent() {
        let ev = TombstoneEvidence::default();
        let ops = diff_snapshot(&[(npc(1), row(1, 1))], &snap(vec![state(1, 1)], None), &ev);
        assert_eq!(ops, vec![DiffOp::Update(state(1, 1))]);
    }

    #[test]
    fn vanished_row_without_evidence_is_out_of_scope() {
        let ev = TombstoneEvidence::default();
        let ops = diff_snapshot(&[(npc(1), row(1, 1))], &snap(vec![], None), &ev);
        assert_eq!(
            ops,
            vec![DiffOp::Despawn {
                actor: npc(1),
                destroyed: false
            }]
        );
    }

    #[test]
    fn vanished_row_with_evidence_is_destroyed() {
        let mut ev = TombstoneEvidence::default();
        ev.record(row(1, 1), Instant::now());
        let ops = diff_snapshot(&[(npc(1), row(1, 1))], &snap(vec![], None), &ev);
        assert_eq!(
            ops,
            vec![DiffOp::Despawn {
                actor: npc(1),
                destroyed: true
            }]
        );
    }

    #[test]
    fn older_generation_evidence_does_not_destroy_newer_incarnation() {
        let mut ev = TombstoneEvidence::default();
        ev.record(row(1, 1), Instant::now());
        assert!(ev.destroyed(row(1, 1)));
        assert!(!ev.destroyed(row(1, 2)));
        // Another zone's row with the same number is somebody else.
        let elsewhere = NetId {
            zone_id: 1,
            ..row(1, 1)
        };
        assert!(!ev.destroyed(elsewhere));
    }

    #[test]
    fn generation_change_on_live_row_is_replace() {
        let ev = TombstoneEvidence::default();
        let ops = diff_snapshot(&[(npc(1), row(1, 1))], &snap(vec![state(1, 2)], None), &ev);
        assert_eq!(ops, vec![DiffOp::Replace(state(1, 2))]);
    }

    #[test]
    fn own_row_is_fully_excluded() {
        let ev = TombstoneEvidence::default();
        // Own row present in snapshot and in the index (binding entry):
        // neither side may produce an op (contract §2.1).
        let ops = diff_snapshot(
            &[(npc(7), row(7, 1))],
            &snap(vec![state(7, 1)], Some(npc(7))),
            &ev,
        );
        assert!(ops.is_empty());
    }

    #[test]
    fn stale_generation_sample_does_not_attach() {
        let mut r = Replication::default();
        let mut world = World::new();
        r.apply_snapshot(&mut world, &snap(vec![state(1, 1)], None));
        // A respawned incarnation replaces the proxy...
        let mut newer = state(1, 2);
        newer.pos = [9.0, 9.0, 9.0];
        newer.server_time_us = 100;
        r.apply_snapshot(&mut world, &snap(vec![newer], None));
        // ...and a late sample from the old incarnation must not attach.
        let mut stale = state(1, 1);
        stale.pos = [50.0, 0.0, 0.0];
        stale.server_time_us = 200;
        r.push_sample(&stale);
        let buf = &r.buffers[&npc(1)];
        assert_eq!(buf.latest().unwrap().0, [9.0, 9.0, 9.0]);
    }

    /// A player walks on in another zone; whoever has the same `entity_id` there is
    /// somebody else.
    #[test]
    fn a_proxy_is_of_a_person_and_not_of_a_number() {
        let in_zone = |zone_id, entity_id, actor| EntityState {
            row: NetId {
                zone_id,
                ..row(entity_id, 1)
            },
            actor,
            ..state(entity_id, 1)
        };
        let (ann, bob) = (ActorId::Player(7), ActorId::Player(8));
        let dummy = |zone_id| ActorId::Npc {
            zone_id,
            entity_id: 2,
        };
        let mut r = Replication::default();
        let mut world = World::new();
        let two = [in_zone(0, 2, dummy(0)), in_zone(1, 2, dummy(1))];
        let mut all = two.to_vec();
        all.extend([in_zone(0, 1, ann), in_zone(1, 1, bob)]);
        let mut seen = snap(all.clone(), Some(ann));
        // The next zone still has a far row of the player.
        seen.coarse.push(CoarseState {
            row: NetId {
                zone_id: 1,
                ..row(5, 1)
            },
            actor: ann,
            ..coarse(5, 1)
        });
        r.apply_snapshot(&mut world, &seen);
        assert_eq!(world.query::<&NetProxy>().iter().count(), 3);
        assert_eq!(world.query::<&NetLocalPlayer>().iter().count(), 1);
        assert_eq!(r.targetables().len(), 3, "everyone but the player");

        // A hit on one of the two reaches that one.
        r.push_sample(&EntityState { hp: 10.0, ..all[1] });
        let hp = |zone| r.combat_state(shown(dummy(zone), row(2, 1))).unwrap().hp;
        assert_eq!([hp(0), hp(1)], [50.0, 10.0]);

        // From a row that Bob is not shown by, with the same number.
        let bobs = r.combat_state(shown(bob, row(1, 1))).unwrap().hp;
        r.push_sample(&EntityState {
            hp: 1.0,
            ..in_zone(2, 1, bob)
        });
        assert_eq!(r.combat_state(shown(bob, row(1, 1))).unwrap().hp, bobs);
    }

    /// The clocks of two zones can be far apart, and each says when somebody was there.
    #[test]
    fn everybody_moves_by_the_clock_of_their_zone() {
        let mut r = Replication::default();
        let mut world = World::new();
        let npc = |zone_id| ActorId::Npc {
            zone_id,
            entity_id: 1,
        };
        let at = |zone_id: u32, x: f32, server_time_us| EntityState {
            row: NetId {
                zone_id,
                ..row(1, 1)
            },
            actor: npc(zone_id),
            pos: [x, 0.0, 0.0],
            server_time_us,
            ..state(1, 1)
        };
        const HOUR: u64 = 3_600_000_000;
        let clocks = [HOUR, 5 * HOUR, 9 * HOUR];
        let states = |x, after| {
            (0..3)
                .map(|n| at(n, x, clocks[n as usize] + after))
                .collect()
        };
        r.apply_snapshot(&mut world, &snap(states(0.0, 0), None));
        r.apply_snapshot(&mut world, &snap(states(10.0, 100_000), None));
        // Half way, and the clock of the last one is not known yet.
        let delay = crate::interp::interp_delay_us(EntityKind::Npc);
        let known = |zone: u32| (zone < 2).then(|| clocks[zone as usize] + 50_000 + delay);
        r.interpolate(&mut world, known);
        let x = |zone| {
            let entity = r.index.get(npc(zone)).expect("shown");
            world.get::<&Transform>(entity).unwrap().position.x
        };
        assert_eq!([x(0), x(1), x(2)], [5.0, 5.0, 10.0]);
    }

    const ANN: ActorId = ActorId::Player(7);
    const HOUR: u64 = 3_600_000_000;

    /// Ann in a zone, whose clock says that many hours more, at `x` and so much later.
    fn ann(zone_id: u32, x: f32, after_ms: u64) -> EntityState {
        EntityState {
            row: in_zone(zone_id, 1),
            actor: ANN,
            pos: [x, 0.0, 0.0],
            yaw: 0.0,
            server_time_us: clock(zone_id, after_ms),
            ..state(1, 1)
        }
    }

    fn far_ann(zone_id: u32, x: f32, after_ms: u64) -> CoarseState {
        CoarseState {
            row: in_zone(zone_id, 1),
            actor: ANN,
            pos: [x, 0.0, 0.0],
            server_time_us: clock(zone_id, after_ms),
        }
    }

    fn in_zone(zone_id: u32, generation: u32) -> NetId {
        NetId {
            zone_id,
            entity_id: 10 + u64::from(zone_id),
            generation,
        }
    }

    /// Zone 0 is ahead of zone 1.
    fn clock(zone_id: u32, after_ms: u64) -> u64 {
        HOUR * (5 - 4 * u64::from(zone_id)) + after_ms * 1000
    }

    /// Somebody who sees Ann, frame by frame.
    struct Observer {
        r: Replication,
        world: World,
        first: Option<(hecs::Entity, hecs::Entity)>,
    }

    impl Observer {
        fn new() -> Self {
            Self {
                r: Replication::default(),
                world: World::new(),
                first: None,
            }
        }

        fn sees(&mut self, full: &[EntityState], far: &[CoarseState]) {
            let seen = snap_tiers(full.to_vec(), far.to_vec(), None);
            self.r.apply_snapshot(&mut self.world, &seen);
        }

        /// Ann is the entity that she was, with the same rig. Where she is shown when the
        /// zones are at `now_ms`.
        fn shows(&mut self, now_ms: u64, known: bool) -> f32 {
            let delay = crate::interp::interp_delay_us(EntityKind::Player);
            let now_in = |zone| known.then(|| clock(zone, now_ms) + delay);
            self.r.interpolate(&mut self.world, now_in);
            let entity = self.r.index.get(ANN).expect("shown");
            let rigs: Vec<_> = self
                .world
                .query::<&CharacterRig>()
                .iter()
                .map(|(e, _)| e)
                .collect();
            assert_eq!(rigs.len(), 1);
            let is = (entity, rigs[0]);
            assert_eq!(*self.first.get_or_insert(is), is, "another entity");
            let at = self.world.get::<&Transform>(entity).expect("a place");
            at.position.x
        }
    }

    /// The zones' clocks are hours apart, in either direction.
    #[test]
    fn who_crosses_a_border_walks_on_as_the_same_entity() {
        let mut o = Observer::new();
        o.sees(&[ann(0, 0.0, 0)], &[]);
        o.sees(&[ann(0, 1.0, 100)], &[]);
        assert_eq!(o.shows(50, true), 0.5);
        // From where she is shown, and not from where the old zone had her last.
        o.sees(&[ann(1, 2.0, 200)], &[]);
        assert_eq!(o.shows(100, true), 0.5);
        assert!((o.shows(150, true) - 1.25).abs() < 0.01);
        assert_eq!(o.shows(200, true), 2.0);
        // Of the old zone nothing counts any more.
        o.r.push_sample(&ann(0, 50.0, 300));
        o.r.push_sample(&ann(1, 3.0, 300));
        assert_eq!(o.shows(300, true), 3.0);
        // And back at once, where the clock is hours ahead.
        o.sees(&[ann(0, 2.0, 400)], &[]);
        assert_eq!(o.shows(400, true), 2.0);
    }

    #[test]
    fn a_zone_whose_clock_is_not_known_yet() {
        let mut o = Observer::new();
        o.sees(&[ann(0, 0.0, 0)], &[]);
        o.sees(&[ann(1, 2.0, 200)], &[]);
        assert_eq!(o.shows(0, false), 2.0);
        assert_eq!(o.shows(150, true), 2.0, "not back to where she was");
    }

    #[test]
    fn who_crosses_a_border_far_away_or_comes_near_with_it() {
        let mut o = Observer::new();
        o.sees(&[], &[far_ann(0, 0.0, 0)]);
        o.shows(0, true);
        // Nobody takes the time of the new zone for an older one.
        o.sees(&[], &[far_ann(1, 9.0, 0)]);
        let track = &o.r.coarse[&ANN];
        assert_eq!((track.from[0], track.to[0]), (0.0, 9.0));
        o.sees(&[], &[far_ann(1, 12.0, 1000)]);
        assert_eq!(o.r.coarse[&ANN].to[0], 12.0);
        assert!(o.r.targetables().is_empty());

        let x = o.shows(1000, true);
        o.sees(&[ann(0, 20.0, 2000)], &[]);
        assert_eq!(o.shows(1900, true), x);
        assert_eq!(o.shows(2000, true), 20.0);
        assert_eq!(o.r.targetables().len(), 1);
        o.sees(&[], &[far_ann(1, 22.0, 2000)]);
        let track = &o.r.coarse[&ANN];
        assert_eq!((track.from[0], track.to[0]), (20.0, 22.0));
        o.shows(2000, true);
    }

    /// What the new zone says of her counts, also if its clock is behind.
    #[test]
    fn a_target_and_its_health_go_along() {
        let mut o = Observer::new();
        o.sees(&[ann(0, 0.0, 0)], &[]);
        let (target, _) = o.r.targetables()[0];
        let hurt = EntityState {
            hp: 10.0,
            ..ann(1, 2.0, 0)
        };
        o.sees(&[hurt], &[]);
        assert_eq!(o.r.row(target), Some(in_zone(1, 1)));
        assert_eq!(o.r.combat_state(target).map(|c| c.hp), Some(10.0));
        let dead = EntityState {
            hp: 0.0,
            alive: false,
            ..ann(1, 2.0, 100)
        };
        o.r.push_sample(&dead);
        // The old row, which its zone still has.
        o.r.push_sample(&ann(0, 0.0, 200));
        assert!(!o.r.combat_state(target).expect("there").alive);
        o.shows(200, true);
    }

    #[test]
    fn another_life_in_the_next_zone_is_another_entity() {
        let mut o = Observer::new();
        o.sees(&[ann(0, 0.0, 0)], &[]);
        let before = o.r.index.get(ANN);
        let again = EntityState {
            row: in_zone(1, 2),
            ..ann(1, 2.0, 0)
        };
        o.sees(&[again], &[]);
        assert_ne!(o.r.index.get(ANN), before);
    }

    #[test]
    fn the_local_player_is_not_moved_by_a_handoff() {
        let mut o = Observer::new();
        let mut seen = snap(vec![ann(0, 1.0, 0)], Some(ANN));
        o.r.apply_snapshot(&mut o.world, &seen);
        o.r.set_local_pose(&mut o.world, [3.0, 0.0, 0.0], 0.0);
        seen.entities = vec![ann(1, 2.0, 0)];
        o.r.apply_snapshot(&mut o.world, &seen);
        assert_eq!(o.shows(0, true), 3.0);
        assert_eq!(o.r.index.row(ANN), Some(in_zone(1, 1)));
    }

    #[test]
    fn the_local_player_stays_and_gets_the_new_life() {
        let mut r = Replication::default();
        let mut world = World::new();
        let life = |generation| EntityState {
            actor: ActorId::Player(7),
            pos: [generation as f32, 0.0, 0.0],
            ..state(1, generation)
        };
        let me = ActorId::Player(7);
        let mut first = None;
        for generation in [1, 2] {
            r.apply_snapshot(&mut world, &snap(vec![life(generation)], Some(me)));
            let entity = r.index.get(me).expect("bound");
            assert_eq!(*first.get_or_insert(entity), entity);
            let guid = derive_proxy_guid(shown(me, row(1, generation)));
            assert_eq!(world.get::<&EntityGuid>(entity).unwrap().0, guid);
            let at = world.get::<&Transform>(entity).unwrap().position;
            assert_eq!(at.x, generation as f32);
        }
    }

    #[test]
    fn a_target_is_one_life() {
        let mut r = Replication::default();
        let mut world = World::new();
        r.apply_snapshot(&mut world, &snap(vec![state(1, 1)], None));
        let (target, _) = r.targetables()[0];
        assert_eq!(r.row(target), Some(row(1, 1)));
        r.apply_snapshot(&mut world, &snap(vec![state(1, 2)], None));
        assert_eq!(r.row(target), None);
        assert!(r.combat_state(target).is_none());
    }

    #[test]
    fn stale_combat_sample_never_resurrects() {
        let mut r = Replication::default();
        let mut world = World::new();
        r.apply_snapshot(&mut world, &snap(vec![state(1, 1)], None));
        let mut dead = state(1, 1);
        (dead.hp, dead.alive, dead.server_time_us) = (0.0, false, 100);
        r.push_sample(&dead);
        r.push_sample(&state(1, 1)); // reordered stale sample (t=42, hp 50)
        let c = *r.combat_state(shown(npc(1), row(1, 1))).unwrap();
        assert_eq!((c.hp, c.alive), (0.0, false));
    }

    #[test]
    fn a_hit_on_a_resting_player_counts() {
        let mut r = Replication::default();
        let mut world = World::new();
        r.apply_snapshot(&mut world, &snap(vec![state(1, 1)], None));
        let hit = EntityState {
            hp: 25.0,
            ..state(1, 1)
        };
        r.push_sample(&hit);
        assert_eq!(r.combat_state(shown(npc(1), row(1, 1))).unwrap().hp, 25.0);
    }

    #[test]
    fn full_row_wins_over_coarse_row() {
        // M8 tier precedence: dual membership during a swap must not
        // produce a second op for the same entity.
        let ev = TombstoneEvidence::default();
        let ops = diff_snapshot(
            &[(npc(1), row(1, 1))],
            &snap_tiers(vec![state(1, 1)], vec![coarse(1, 1)], None),
            &ev,
        );
        assert_eq!(ops, vec![DiffOp::Update(state(1, 1))]);
    }

    #[test]
    fn coarse_only_row_spawns_and_updates_light() {
        let ev = TombstoneEvidence::default();
        let ops = diff_snapshot(&[], &snap_tiers(vec![], vec![coarse(2, 1)], None), &ev);
        assert_eq!(ops, vec![DiffOp::SpawnCoarse(coarse(2, 1))]);
        let ops = diff_snapshot(
            &[(npc(2), row(2, 1))],
            &snap_tiers(vec![], vec![coarse(2, 1)], None),
            &ev,
        );
        assert_eq!(ops, vec![DiffOp::UpdateCoarse(coarse(2, 1))]);
    }

    #[test]
    fn coarse_generation_bump_is_replace() {
        let ev = TombstoneEvidence::default();
        let ops = diff_snapshot(
            &[(npc(2), row(2, 1))],
            &snap_tiers(vec![], vec![coarse(2, 2)], None),
            &ev,
        );
        assert_eq!(ops, vec![DiffOp::ReplaceCoarse(coarse(2, 2))]);
    }

    #[test]
    fn tier_handoff_keeps_entity_and_toggles_targetability() {
        let mut r = Replication::default();
        let mut world = World::new();
        // Spawn far, promote to near, demote back — one entity throughout.
        r.apply_snapshot(&mut world, &snap_tiers(vec![], vec![coarse(1, 1)], None));
        let far = r.index.get(npc(1)).expect("far proxy spawned");
        assert!(
            r.targetables().is_empty(),
            "coarse proxy must be untargetable"
        );

        r.apply_snapshot(&mut world, &snap(vec![state(1, 1)], None));
        assert_eq!(
            r.index.get(npc(1)),
            Some(far),
            "promotion replaced the entity"
        );
        assert!(r.buffers.contains_key(&npc(1)) && !r.coarse.contains_key(&npc(1)));
        assert_eq!(r.targetables().len(), 1);

        r.apply_snapshot(&mut world, &snap_tiers(vec![], vec![coarse(1, 1)], None));
        assert_eq!(
            r.index.get(npc(1)),
            Some(far),
            "demotion replaced the entity"
        );
        assert!(!r.buffers.contains_key(&npc(1)) && r.coarse.contains_key(&npc(1)));
        assert!(r.targetables().is_empty());
        assert_eq!(world.len(), 1);
    }

    #[test]
    fn coarse_track_ignores_stale_and_drifts_toward_newest() {
        let mut t = CoarseTrack::new([0.0; 3], 100);
        t.push([10.0, 0.0, 0.0], 50); // stale: ignored
        assert_eq!(t.eval(Instant::now()).0, [0.0; 3]);
        t.push([10.0, 0.0, 0.0], 1_100_000);
        let (pos, yaw) = t.eval(Instant::now() + Duration::from_secs(10));
        assert_eq!(pos, [10.0, 0.0, 0.0]); // clamped at the newest sample
        assert!(yaw.abs() < 1e-6); // facing +X
    }

    #[test]
    fn player_proxy_gets_a_character_rig_and_despawns_with_it() {
        use rust_engine::engine::ecs::hierarchy::Parent;

        let mut r = Replication::default();
        let mut world = World::new();
        let mut s = state(1, 1);
        s.actor = ActorId::Player(7);
        r.apply_snapshot(&mut world, &snap(vec![s], None));

        assert_eq!(world.len(), 2, "proxy + rig child");
        let (rig, owner) = world
            .query::<(&CharacterRig, &Parent)>()
            .iter()
            .map(|(e, (_, p))| (e, p.0))
            .next()
            .expect("player proxy carries a rig");
        assert_eq!(owner, r.index.get(s.actor).unwrap());
        assert_eq!(
            world.get::<&AnimGraphRunner>(rig).unwrap().graph,
            CHARACTER_GRAPH,
            "the rig runs the shipped character graph"
        );
        // No scene names these, so a package has them only if the project says so.
        #[derive(serde::Deserialize)]
        struct Project {
            always_packed: Vec<String>,
        }
        let project = include_str!("../../project.ron");
        let project: Project = ron::from_str(project).expect("no mistake");
        let mesh = world.get::<&MeshRenderer>(rig).expect("has a mesh");
        let named = mesh.material_paths.iter().chain([&mesh.mesh_path]);
        for name in named.map(String::as_str).chain([CHARACTER_GRAPH]) {
            assert!(project.always_packed.iter().any(|n| n == name), "{name}");
        }
        drop(mesh);

        // Out of scope: the rig must not outlive its proxy.
        r.apply_snapshot(&mut world, &snap(vec![], None));
        assert_eq!(world.len(), 0);
    }

    #[test]
    fn evidence_prunes_on_ttl() {
        let mut ev = TombstoneEvidence::default();
        let old = Instant::now() - Duration::from_secs(TOMBSTONE_TTL_SECS + 1);
        ev.record(row(1, 1), old);
        ev.prune(Instant::now());
        assert!(!ev.destroyed(row(1, 1)));
    }
}
