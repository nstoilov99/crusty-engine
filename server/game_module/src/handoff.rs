//! How a player gets from this zone to the next one: ADR 0006, decisions 1 to 6, and the
//! identity contract, §§ 4.5 and 6.
//!
//! A handoff is one call, and its result ends it. The old zone writes a `transit` row and
//! queues `admit_player` in one transaction; from then on nothing here touches the player.
//! The new zone inserts them, or refuses. The result deletes the old rows, or only the
//! `transit` row. A result that got lost is asked for.

use std::sync::Arc;

use game_shared::border::{Place, Walls};
use game_shared::net::schema::MAX_UNANSWERED;
use glam::Vec3;
use spacetimedb::spacetimedb_lib::bsatn;
use spacetimedb::{reducer, table, ConnectionId, Identity, ReducerContext, SpacetimeType, Table};

use crate::hits::TravellingHit;
use crate::neighbour;
use crate::*;

/// The form of a [`Traveller`]. A zone that does not know it refuses, and then the player
/// stays where they are.
const TRAVELLER: u8 = 2;
/// A call that is older is refused: nobody is moved long after the fact.
pub const OLDEST_CALL_MICROS: i64 = 2_000_000;
/// How long a neighbour may be silent before the border to it closes.
const SILENT_MICROS: i64 = 2_000_000;
/// How long a player waits for their client in the zone that has them.
const TAKE_OVER_MICROS: i64 = 2_000_000;
/// After a handoff was rolled back, until the next one.
const OFFER_AGAIN_MICROS: i64 = 1_000_000;
/// For whoever lost the connection.
const KEEPS_PLACE_MICROS: i64 = 60_000_000;
/// An hour of `tick`, which does not count while the server is down.
const LOG_TICKS: u64 = 36_000;
const TICKS_PER_SEC: u64 = 1000 / TICK_INTERVAL_MS;
/// The one answer that rolls a handoff back whose result got lost.
const UNKNOWN: &str = "unknown transfer";

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

/// A player whom this zone has let go, until it knows how that ended. While the row is there,
/// nobody moves, hits or logs in the player here. Not secret: to know the id allows nothing.
#[table(accessor = transit, public)]
pub struct Transit {
    #[primary_key]
    player: Identity,
    /// See [`transfer_id`].
    #[unique]
    transfer: u64,
    to_zone: u32,
    epoch: u32,
    started_at_micros: i64,
    /// The connection that played, only to notice that it ends.
    session: Option<ConnectionId>,
    left: bool,
}

/// Where a player went from here, until they come back.
#[table(accessor = moved_to, public)]
pub struct MovedTo {
    #[primary_key]
    player: Identity,
    /// What an attack at them knows.
    #[index(btree)]
    character_id: u64,
    zone_id: u32,
}

/// Whether players are handed over to a neighbour now. A closed border is a wall.
#[table(accessor = border, public)]
pub struct Border {
    /// The neighbour's.
    #[primary_key]
    zone_id: u32,
    state: BorderState,
}

/// Why one is closed, for the player who stands at it.
#[derive(SpacetimeType, Clone, Copy, PartialEq)]
pub enum BorderState {
    Open,
    /// The neighbour has no room.
    Full,
    /// It does not answer, or is of another world.
    Silent,
}

/// What this zone knows of a neighbour.
#[table(accessor = neighbour_state)]
#[derive(Clone, PartialEq)]
pub struct NeighbourState {
    #[primary_key]
    zone_id: u32,
    /// What it last told: for how many players it has room, and its world. 0 before.
    room: u32,
    world: u64,
    /// The last call that told it about this zone, 0 if it was answered.
    call: u64,
    called_at_micros: i64,
    /// When the last call was sent that was answered.
    answered_at_micros: i64,
}

/// Whom this zone took in, so that a neighbour can ask. The neighbour says from which
/// transfer on it still may.
#[table(accessor = admitted)]
pub struct Admitted {
    #[primary_key]
    transfer: u64,
}

/// A player who was handed over to this zone, or rolled back in it, and whose client has not
/// come yet. It is the right to one `take_over`, and by it the client knows which zone has its
/// player, also if it never saw the `transit` row.
#[table(accessor = arrival, public)]
pub struct Arrival {
    #[primary_key]
    entity_id: u64,
    #[unique]
    player: Identity,
    transfer: u64,
    until_micros: i64,
}

/// Whose client has taken over, until its first input is applied. Only for the log.
#[table(accessor = taken_over)]
pub struct TakenOver {
    #[primary_key]
    entity_id: u64,
    player: Identity,
    transfer: u64,
}

/// What a session needs to cross a border. There is no row before it said anything.
#[table(accessor = crossing)]
pub struct Crossing {
    #[primary_key]
    entity_id: u64,
    /// The neighbours that the client is connected to.
    connected: Vec<u32>,
    /// After a rollback.
    not_before_micros: i64,
}

/// Whoever lost the connection can come back for a while, however full the zone is.
#[table(accessor = keeps_place)]
pub struct KeepsPlace {
    #[primary_key]
    entity_id: u64,
    until_micros: i64,
}

#[derive(SpacetimeType, Clone, Copy, PartialEq)]
pub enum Happened {
    /// `enter_world` installed a session.
    LoggedIn,
    /// The session's connection ended.
    LoggedOut,
    /// The old zone let go.
    LetGo,
    /// In the new zone.
    Admitted,
    /// In the old zone.
    Committed,
    RolledBack,
    /// The client is there again, in the new zone or in the old one.
    TakenOver,
    /// Its first input after that.
    FirstInput,
    /// It did not come.
    Lapsed,
}

/// For the audit, which puts the logs of all zones together.
#[table(accessor = handoff_log)]
pub struct HandoffLog {
    #[primary_key]
    #[auto_inc]
    id: u64,
    /// Of `clock`.
    #[index(btree)]
    tick: u64,
    at_micros: i64,
    player: Identity,
    /// 0 for a login or a logout.
    #[index(btree)]
    transfer: u64,
    what: Happened,
    /// Of `LetGo`. The old zone is in the transfer's id.
    to_zone: Option<u32>,
}

/// See [`dev_fail_results`].
#[table(accessor = failing_results)]
pub struct FailingResults {
    #[primary_key]
    id: u32, // always 0
}

/// See the feature in `Cargo.toml`.
#[cfg(feature = "another_build")]
#[table(accessor = another_build)]
pub struct AnotherBuild {
    #[primary_key]
    id: u32,
}

#[table(accessor = admit_outbox, outbox(neighbour::admit_player))]
pub struct AdmitOutbox {
    #[primary_key]
    #[auto_inc]
    msg_id: u64,
    #[target]
    target: neighbour::Identity,
    #[index(btree)]
    transfer: u64,
    traveller: Vec<u8>,
}

#[table(accessor = ask_outbox, outbox(neighbour::ask_transfer))]
pub struct AskOutbox {
    #[primary_key]
    #[auto_inc]
    msg_id: u64,
    #[target]
    target: neighbour::Identity,
    #[index(btree)]
    transfer: u64,
}

// Of its own, so that no handoff holds it up. Its result is not needed: a call that is gone
// was answered.
#[table(accessor = report_outbox, outbox(neighbour::report_to_neighbour))]
pub struct ReportOutbox {
    #[primary_key]
    #[auto_inc]
    msg_id: u64,
    #[target]
    target: neighbour::Identity,
    room: u32,
    oldest_open: u64,
    world: u64,
}

/// Everything that a player is, and the account. It travels as bytes, so that a later field
/// changes neither the outbox nor the call. Change it, and [`TRAVELLER`] goes up.
#[derive(SpacetimeType)]
struct Traveller {
    sent_at_micros: i64,
    /// Both zones have to stand on the same ground.
    world: u64,
    player: Identity,
    character_id: u64,
    name: String,
    created_at_micros: i64,
    generation: u32,
    epoch: u32,
    handoffs: u32,
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    yaw: f32,
    grounded: bool,
    last_applied_seq: u32,
    hp: f32,
    hp_max: f32,
    mana: f32,
    mana_max: f32,
    gcd_until_micros: i64,
    cooldowns: Vec<TravellingCooldown>,
    hits: Vec<TravellingHit>,
}

#[derive(SpacetimeType)]
struct TravellingCooldown {
    ability_id: u16,
    started_at_micros: i64,
    ready_at_micros: i64,
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// The `n`th number of a zone, that no other zone gives. Of a zone below 65536, see § 1.1 of the contract.
pub fn unique_number(zone_id: u32, n: u64) -> u64 {
    u64::from(zone_id) << 48 | n
}

/// The `n`th transfer that a zone starts. Numbers of one zone follow each other.
fn transfer_id(from_zone: u32, n: u64) -> u64 {
    unique_number(from_zone, n)
}

fn from_zone(transfer: u64) -> u32 {
    (transfer >> 48) as u32
}

fn log(ctx: &ReducerContext, what: Happened, player: Identity, transfer: u64) {
    log_to(ctx, what, player, transfer, None);
}

fn log_to(
    ctx: &ReducerContext,
    what: Happened,
    player: Identity,
    transfer: u64,
    to_zone: Option<u32>,
) {
    let tick = ctx.db.clock().id().find(0).map_or(0, |clock| clock.tick);
    ctx.db.handoff_log().insert(HandoffLog {
        id: 0,
        tick,
        at_micros: now_micros(ctx),
        player,
        transfer,
        what,
        to_zone,
    });
}

/// Whether this zone has let them go and does not know yet how that ended.
pub fn in_transit(ctx: &ReducerContext, player: Identity) -> bool {
    ctx.db.transit().player().find(player).is_some()
}

/// Somebody whom this zone has let go, as far as it knows.
pub enum InTransit {
    /// The call to the next zone has not run, or its result is not back.
    Called,
    /// The call has run, and its result got lost.
    To(u32),
}

pub fn in_transit_to(ctx: &ReducerContext, player: Identity) -> Option<InTransit> {
    let transit = ctx.db.transit().player().find(player)?;
    let calls = ctx.db.admit_outbox().transfer().filter(transit.transfer);
    Some(match calls.count() {
        0 => InTransit::To(transit.to_zone),
        _ => InTransit::Called,
    })
}

/// Where somebody went from here who is not here any more.
pub fn moved_to_zone(ctx: &ReducerContext, character_id: u64) -> Option<u32> {
    let table = ctx.db.moved_to();
    let mut moved = table.character_id().filter(character_id);
    moved.next().map(|moved| moved.zone_id)
}

/// Whether this is a neighbour that answers.
pub fn answers(ctx: &ReducerContext, zone_id: u32) -> bool {
    let border = ctx.db.border().zone_id().find(zone_id);
    border.is_some_and(|border| border.state != BorderState::Silent)
}

/// Whether their client is still on its way here.
pub fn is_arriving(ctx: &ReducerContext, entity_id: u64) -> bool {
    ctx.db.arrival().entity_id().find(entity_id).is_some()
}

pub fn arriving(ctx: &ReducerContext) -> Vec<u64> {
    (ctx.db.arrival().iter())
        .map(|arrival| arrival.entity_id)
        .collect()
}

pub fn world(ctx: &ReducerContext) -> u64 {
    let config = ctx.db.config().id().find(0);
    config.map_or(0, |config| config.collision_manifest_hash)
}

/// For how many more players there is room.
fn room(ctx: &ReducerContext) -> u32 {
    let taken = ctx.db.held_intent().count()
        + ctx.db.transit().count()
        + ctx.db.keeps_place().count()
        + ctx.db.arrival().count();
    let limit = ctx.db.config().id().find(0).map_or(0, |c| c.player_limit);
    u64::from(limit).saturating_sub(taken) as u32
}

/// Whether a player may log in: there is room, or they are counted already.
pub fn has_room_for(ctx: &ReducerContext, entity_id: Option<u64>) -> bool {
    let counted = entity_id.is_some_and(|id| {
        ctx.db.held_intent().entity_id().find(id).is_some()
            || ctx.db.keeps_place().entity_id().find(id).is_some()
            || ctx.db.arrival().entity_id().find(id).is_some()
    });
    counted || room(ctx) > 0
}

/// Somebody logged in, so nothing of an earlier session counts any more.
pub fn logged_in(ctx: &ReducerContext, player: Identity, entity_id: u64) {
    ctx.db.arrival().entity_id().delete(entity_id);
    ctx.db.taken_over().entity_id().delete(entity_id);
    ctx.db.crossing().entity_id().delete(entity_id);
    ctx.db.keeps_place().entity_id().delete(entity_id);
    log(ctx, Happened::LoggedIn, player, 0);
}

fn keep_place(ctx: &ReducerContext, entity_id: u64) {
    stays_there(ctx, entity_id);
    ctx.db.taken_over().entity_id().delete(entity_id);
    ctx.db.crossing().entity_id().delete(entity_id);
    ctx.db.keeps_place().entity_id().delete(entity_id);
    ctx.db.keeps_place().insert(KeepsPlace {
        entity_id,
        until_micros: now_micros(ctx) + KEEPS_PLACE_MICROS,
    });
}

/// The connection of a session ended.
pub fn logged_out(ctx: &ReducerContext, player: Identity, entity_id: u64) {
    keep_place(ctx, entity_id);
    log(ctx, Happened::LoggedOut, player, 0);
}

/// Also of a player who is under way, and whose row has no session.
pub fn connection_ended(ctx: &ReducerContext) {
    let transit = ctx.db.transit().player().find(ctx.sender());
    if let Some(transit) = transit.filter(|t| t.session == ctx.connection_id()) {
        ctx.db.transit().player().update(Transit {
            left: true,
            ..transit
        });
    }
}

/// Why `enter_world` has to refuse somebody who is not here. The client follows the rows and
/// not the text.
pub fn elsewhere(ctx: &ReducerContext) -> Option<String> {
    if in_transit(ctx, ctx.sender()) {
        return Some("you are on your way to another zone".into());
    }
    let moved = ctx.db.moved_to().player().find(ctx.sender())?;
    Some(format!("you are in zone {}", moved.zone_id))
}

// ---------------------------------------------------------------------------
// Borders
// ---------------------------------------------------------------------------

/// The borders of this zone during one transaction.
pub struct Borders {
    pub place: Arc<Place>,
    /// Those that are open at all.
    open: Vec<u32>,
}

impl Borders {
    /// `None` for a zone without a neighbour.
    pub fn now(ctx: &ReducerContext) -> Option<Self> {
        let here = this_zone(ctx)?.zone_id;
        let (zones, borders) = (ctx.db.zone(), ctx.db.border());
        let open = borders
            .iter()
            .filter(|border| border.state == BorderState::Open);
        Some(Self {
            place: Arc::new(Place::new(
                here,
                zones.iter().map(|z| (z.zone_id, z.places())),
            )?),
            open: open.map(|border| border.zone_id).collect(),
        })
    }

    /// As they are for this player, who is there. Inside the zone it is not asked which are
    /// open: no tick gets from there to a wall.
    pub fn walls_for(&self, ctx: &ReducerContext, entity_id: u64, at: Vec3) -> Walls {
        let mut open = Vec::new();
        if self.place.outside(at) > 0.0 {
            let crossing = ctx.db.crossing().entity_id().find(entity_id);
            open = crossing.map_or(open, |crossing| crossing.connected);
            open.retain(|zone| self.open.contains(zone));
        }
        Walls::new(self.place.clone(), open)
    }
}

/// The zone of that number, if this player may go there now. `walls` is from
/// [`Borders::walls_for`]. The one rule for whoever walks and for `dev_teleport`.
pub fn way_to(
    ctx: &ReducerContext,
    zone_id: u32,
    p: &Player,
    walls: &Walls,
    now: i64,
) -> Option<Zone> {
    if p.session.is_none() || !p.alive || !walls.is_open(zone_id) {
        return None;
    }
    let crossing = ctx.db.crossing().entity_id().find(p.entity_id)?;
    let zone = || ctx.db.zone().zone_id().find(zone_id);
    (now >= crossing.not_before_micros).then(zone).flatten()
}

/// The client says to which neighbours it is connected. Over a border to another one the
/// player does not get: nobody would be there to play them.
#[reducer]
pub fn connected_to(ctx: &ReducerContext, zones: Vec<u32>) -> Result<(), String> {
    let p = ctx.db.player().owner_identity().find(ctx.sender());
    let p = p
        .filter(|p| p.session.is_some() && p.session == ctx.connection_id())
        .ok_or("not the active session")?;
    set_connected(ctx, p.entity_id, zones)
}

fn set_connected(ctx: &ReducerContext, entity_id: u64, zones: Vec<u32>) -> Result<(), String> {
    let known = ctx.db.zone().count();
    if zones.len() as u64 > known {
        return Err(format!("the world has only {known} zones"));
    }
    set_crossing(ctx, entity_id, |crossing| crossing.connected = zones);
    Ok(())
}

fn set_crossing(ctx: &ReducerContext, entity_id: u64, change: impl FnOnce(&mut Crossing)) {
    let was = ctx.db.crossing().entity_id().find(entity_id);
    let is_new = was.is_none();
    let mut crossing = was.unwrap_or(Crossing {
        entity_id,
        connected: Vec::new(),
        not_before_micros: 0,
    });
    change(&mut crossing);
    match is_new {
        true => ctx.db.crossing().insert(crossing),
        false => ctx.db.crossing().entity_id().update(crossing),
    };
}

/// What a neighbour tells about itself each second (ADR 0006, decision 3): for how many
/// players it has room, which of its transfers to this zone is the oldest that is still open,
/// and its world. Only for its database.
#[reducer]
pub fn report_to_neighbour(
    ctx: &ReducerContext,
    room: u32,
    oldest_open: u64,
    world: u64,
) -> Result<(), String> {
    let zone_id = require_neighbour(ctx)?;
    let state = neighbour_state(ctx, zone_id);
    set_neighbour_state(
        ctx,
        NeighbourState {
            room,
            world,
            ..state
        },
    );
    // It will not ask for those any more.
    let over: Vec<u64> = ctx
        .db
        .admitted()
        .iter()
        .map(|admitted| admitted.transfer)
        .filter(|id| from_zone(*id) == zone_id && *id < oldest_open)
        .collect();
    for transfer in over {
        ctx.db.admitted().transfer().delete(transfer);
    }
    Ok(())
}

fn neighbour_state(ctx: &ReducerContext, zone_id: u32) -> NeighbourState {
    let state = ctx.db.neighbour_state().zone_id().find(zone_id);
    state.unwrap_or(NeighbourState {
        zone_id,
        room: 0,
        world: 0,
        call: 0,
        called_at_micros: 0,
        answered_at_micros: 0,
    })
}

fn set_neighbour_state(ctx: &ReducerContext, state: NeighbourState) {
    let table = ctx.db.neighbour_state();
    match table.zone_id().find(state.zone_id) {
        None => _ = table.insert(state),
        Some(was) if was != state => _ = table.zone_id().update(state),
        Some(_) => {}
    }
}

/// Part of `tick`.
pub fn tick(ctx: &ReducerContext, here: &Zone, tick: u64, now: i64) {
    lapse(ctx, now);
    let second = tick.is_multiple_of(TICKS_PER_SEC);
    let world = world(ctx);
    let room = second.then(|| room(ctx));
    let places = here.places();
    for zone in ctx.db.zone().iter() {
        if zone.zone_id == here.zone_id || !touch(&zone.places(), &places) {
            continue;
        }
        let mut state = neighbour_state(ctx, zone.zone_id);
        if state.call != 0 && ctx.db.report_outbox().msg_id().find(state.call).is_none() {
            state.call = 0;
            state.answered_at_micros = state.called_at_micros;
        }
        set_border(
            ctx,
            Border {
                zone_id: zone.zone_id,
                state: if state.world != world || now - state.answered_at_micros > SILENT_MICROS {
                    BorderState::Silent
                } else if state.room == 0 {
                    BorderState::Full
                } else {
                    BorderState::Open
                },
            },
        );
        if let Some(room) = room.filter(|_| state.call == 0) {
            let report = ctx.db.report_outbox().insert(ReportOutbox {
                msg_id: 0,
                target: neighbour::Identity(zone.database),
                room,
                oldest_open: oldest_open(ctx, here.zone_id, zone.zone_id),
                world,
            });
            state.call = report.msg_id;
            state.called_at_micros = now;
        }
        set_neighbour_state(ctx, state);
    }
    if second {
        ask_for_lost_results(ctx);
        forget(ctx, tick, now);
        attacks::forget(ctx, now);
    }
}

fn set_border(ctx: &ReducerContext, border: Border) {
    let table = ctx.db.border();
    match table.zone_id().find(border.zone_id) {
        None => _ = table.insert(border),
        // Every client of the zone gets a change.
        Some(was) if was.state != border.state => _ = table.zone_id().update(border),
        Some(_) => {}
    }
}

/// Among the transfers to that zone, or the next one there will be.
fn oldest_open(ctx: &ReducerContext, here: u32, to_zone: u32) -> u64 {
    let transits = ctx.db.transit();
    let open = transits.iter().filter(|t| t.to_zone == to_zone);
    let next = ctx.db.entity_allocator().id().find(0);
    let next = next.map_or(0, |next| next.next_transfer);
    open.map(|t| t.transfer)
        .min()
        .unwrap_or(transfer_id(here, next))
}

// ---------------------------------------------------------------------------
// The handoff
// ---------------------------------------------------------------------------

/// The player goes to that zone, as `own` has them. Their rows here stay as they are, so a
/// rollback has them where they were before the step that took them over, and the client sends
/// the inputs since then again.
pub fn let_go(ctx: &ReducerContext, mut p: Player, own: OwnPlayer, to: &Zone, now: i64) {
    let (Some(here), Some(account)) = (
        this_zone(ctx),
        ctx.db.account().identity().find(p.owner_identity),
    ) else {
        log::error!("player {} has no account and stays", p.entity_id);
        return;
    };
    let mut allocator = ctx
        .db
        .entity_allocator()
        .id()
        .find(0)
        .expect("allocator row must exist after init");
    let transfer = transfer_id(here.zone_id, allocator.next_transfer);
    allocator.next_transfer += 1;
    ctx.db.entity_allocator().id().update(allocator);

    let player = p.owner_identity;
    let cooldowns = ctx.db.ability_cooldown();
    let cooldowns = cooldowns.entity_id().filter(p.entity_id);
    let traveller = Traveller {
        sent_at_micros: now,
        world: world(ctx),
        player,
        character_id: p.character_id,
        name: account.name,
        created_at_micros: account.created_at_micros,
        generation: p.generation,
        epoch: p.epoch,
        handoffs: p.handoffs,
        x: own.x,
        y: own.y,
        z: own.z,
        vx: own.vx,
        vy: own.vy,
        vz: own.vz,
        yaw: own.yaw,
        grounded: own.grounded,
        last_applied_seq: own.last_applied_seq,
        hp: p.hp,
        hp_max: p.hp_max,
        mana: own.mana,
        mana_max: own.mana_max,
        gcd_until_micros: own.gcd_until_micros,
        cooldowns: cooldowns
            .map(|c| TravellingCooldown {
                ability_id: c.ability_id,
                started_at_micros: c.started_at_micros,
                ready_at_micros: c.ready_at_micros,
            })
            .collect(),
        hits: hits::done_with(ctx, p.character_id, now),
    };
    let mut bytes = vec![TRAVELLER];
    bytes.extend(bsatn::to_vec(&traveller).expect("plain numbers and a text"));

    ctx.db.transit().insert(Transit {
        player,
        transfer,
        to_zone: to.zone_id,
        epoch: p.epoch,
        started_at_micros: now,
        session: p.session.take(),
        left: false,
    });
    ctx.db.admit_outbox().insert(AdmitOutbox {
        msg_id: 0,
        target: neighbour::Identity(to.database),
        transfer,
        traveller: bytes,
    });
    go_offline(ctx, p.entity_id);
    ctx.db.active_cast().entity_id().delete(p.entity_id);
    ctx.db.taken_over().entity_id().delete(p.entity_id);
    ctx.db.player().entity_id().update(p);
    log_to(ctx, Happened::LetGo, player, transfer, Some(to.zone_id));
}

/// Takes a player in from a neighbour's zone, whose database calls this. The same transfer a
/// second time changes nothing and is no error.
#[reducer]
pub fn admit_player(ctx: &ReducerContext, transfer: u64, traveller: Vec<u8>) -> Result<(), String> {
    require_transfer_of_sender(ctx, transfer)?;
    if ctx.db.admitted().transfer().find(transfer).is_some() {
        return Ok(());
    }
    let t: Traveller = match traveller.split_first() {
        Some((&TRAVELLER, rest)) => bsatn::from_slice(rest).map_err(|e| e.to_string())?,
        version => return Err(format!("no player of the form {TRAVELLER}: {version:?}")),
    };
    let now = now_micros(ctx);
    let here = open_zone(ctx)?;
    if t.world != world(ctx) {
        return Err(format!("this is another world than {:016x}", t.world));
    }
    if now - t.sent_at_micros > OLDEST_CALL_MICROS {
        return Err("the call is too old".into());
    }
    let at = Vec3::new(t.x, t.y, t.z);
    if !at.is_finite() || !here.cells.contains(&cell_id_from_position(t.x, t.y)) {
        return Err(format!("{at} is not in zone {}", here.zone_id));
    }
    let still_here = ctx.db.player().owner_identity().find(t.player).is_some()
        || ctx.db.account().identity().find(t.player).is_some()
        || in_transit(ctx, t.player);
    if still_here {
        return Err("the player is still here".into());
    }
    if room(ctx) == 0 {
        return Err("this zone is full".into());
    }

    ctx.db.account().insert(Account {
        identity: t.player,
        character_id: t.character_id,
        name: t.name,
        created_at_micros: t.created_at_micros,
    });
    let entity_id = alloc_entity_id(ctx);
    let who = Who {
        entity_id,
        generation: t.generation,
        character_id: t.character_id,
        handoffs: t.handoffs + 1,
    };
    let p = Player {
        entity_id,
        generation: t.generation,
        owner_identity: t.player,
        character_id: t.character_id,
        // Nobody steps them before their client is here.
        session: None,
        hp: t.hp,
        hp_max: t.hp_max,
        alive: true,
        respawn_at_micros: 0,
        cell_id: cell_id_from_position(t.x, t.y),
        epoch: t.epoch,
        handoffs: who.handoffs,
    };
    let own = OwnPlayer {
        entity_id,
        owner_identity: t.player,
        x: t.x,
        y: t.y,
        z: t.z,
        vx: t.vx,
        vy: t.vy,
        vz: t.vz,
        yaw: t.yaw,
        grounded: t.grounded,
        last_applied_seq: t.last_applied_seq,
        mana: t.mana,
        mana_max: t.mana_max,
        gcd_until_micros: t.gcd_until_micros,
    };
    insert_player(ctx, p, own);
    write_coarse(ctx, who, at, now);
    for c in t.cooldowns {
        ctx.db.ability_cooldown().insert(AbilityCooldown {
            key: combat::cooldown_key(entity_id, AbilityId(c.ability_id)),
            entity_id,
            ability_id: c.ability_id,
            started_at_micros: c.started_at_micros,
            ready_at_micros: c.ready_at_micros,
        });
    }
    ctx.db.moved_to().player().delete(t.player);
    ctx.db.admitted().insert(Admitted { transfer });
    may_take_over(ctx, entity_id, t.player, transfer, now);
    log(ctx, Happened::Admitted, t.player, transfer);
    hits::bring_hits(ctx, t.character_id, t.hits);
    attacks::catch_up(ctx, entity_id, t.sent_at_micros, now);
    Ok(())
}

/// A neighbour's database asks whether its transfer was admitted, because the result got lost.
/// [`UNKNOWN`] says that it was not, and never will be: the call ran before the question.
#[reducer]
pub fn ask_transfer(ctx: &ReducerContext, transfer: u64) -> Result<(), String> {
    require_transfer_of_sender(ctx, transfer)?;
    match ctx.db.admitted().transfer().find(transfer) {
        Some(_) => Ok(()),
        None => Err(UNKNOWN.into()),
    }
}

fn require_transfer_of_sender(ctx: &ReducerContext, transfer: u64) -> Result<(), String> {
    match require_neighbour(ctx)? {
        zone if zone == from_zone(transfer) => Ok(()),
        zone => Err(format!("{transfer:x} is no transfer of zone {zone}")),
    }
}

#[reducer(on_result(admit_outbox))]
pub fn on_admit_result(
    ctx: &ReducerContext,
    call: AdmitOutbox,
    result: Result<(), String>,
) -> Result<(), String> {
    results_work(ctx)?;
    match result {
        Ok(()) => commit(ctx, call.transfer),
        Err(why) => {
            log::info!("transfer {:x} is refused: {why}", call.transfer);
            roll_back(ctx, call.transfer);
        }
    }
    Ok(())
}

#[reducer(on_result(ask_outbox))]
pub fn on_ask_result(
    ctx: &ReducerContext,
    call: AskOutbox,
    result: Result<(), String>,
) -> Result<(), String> {
    results_work(ctx)?;
    match result {
        Ok(()) => commit(ctx, call.transfer),
        Err(why) if why == UNKNOWN => roll_back(ctx, call.transfer),
        // It is asked again.
        Err(why) => log::warn!(
            "transfer {:x} is not known to be over: {why}",
            call.transfer
        ),
    }
    Ok(())
}

/// The new zone has the player.
fn commit(ctx: &ReducerContext, transfer: u64) {
    let Some(transit) = ctx.db.transit().transfer().find(transfer) else {
        return;
    };
    let player = transit.player;
    ctx.db.transit().player().delete(player);
    if let Some(p) = ctx.db.player().owner_identity().find(player) {
        let id = p.entity_id;
        ctx.db.moved_to().insert(MovedTo {
            player,
            character_id: p.character_id,
            zone_id: transit.to_zone,
        });
        // No tombstone: nobody died (contract § 3.1).
        ctx.db.player().entity_id().delete(id);
        ctx.db.player_pos().entity_id().delete(id);
        ctx.db.own_player().entity_id().delete(id);
        ctx.db.entity_coarse().entity_id().delete(id);
        ctx.db.ability_cooldown().entity_id().delete(id);
        ctx.db.crossing().entity_id().delete(id);
    }
    ctx.db.account().identity().delete(player);
    log(ctx, Happened::Committed, player, transfer);
}

/// The new zone does not have the player, and never will by this transfer.
fn roll_back(ctx: &ReducerContext, transfer: u64) {
    let Some(transit) = ctx.db.transit().transfer().find(transfer) else {
        return;
    };
    let player = transit.player;
    ctx.db.transit().player().delete(player);
    log(ctx, Happened::RolledBack, player, transfer);
    let Some(p) = ctx.db.player().owner_identity().find(player) else {
        return;
    };
    if transit.left {
        keep_place(ctx, p.entity_id);
        return;
    }
    let now = now_micros(ctx);
    set_crossing(ctx, p.entity_id, |crossing| {
        crossing.not_before_micros = now + OFFER_AGAIN_MICROS;
    });
    may_take_over(ctx, p.entity_id, player, transfer, now);
    attacks::catch_up(ctx, p.entity_id, transit.started_at_micros, now);
}

fn may_take_over(ctx: &ReducerContext, entity_id: u64, player: Identity, transfer: u64, now: i64) {
    ctx.db.arrival().insert(Arrival {
        entity_id,
        player,
        transfer,
        until_micros: now + TAKE_OVER_MICROS,
    });
}

/// The client is in the zone that has its player after a handoff, and brings every input that
/// has no answer. It works once, and only for whom the transfer is for (contract § 4.5).
/// `connected` is as in [`connected_to`]: the inputs may lead over the next border at once.
#[reducer]
pub fn take_over(
    ctx: &ReducerContext,
    transfer: u64,
    epoch: u32,
    connected: Vec<u32>,
    inputs: Vec<InputSample>,
) -> Result<(), String> {
    let conn = ctx
        .connection_id()
        .ok_or("take_over requires a client connection")?;
    let no_right = "no player waits for this transfer";
    let p = ctx.db.player().owner_identity().find(ctx.sender());
    let mut p = p.ok_or(no_right)?;
    let arrival = ctx.db.arrival().entity_id().find(p.entity_id);
    let arrival = arrival
        .filter(|a| a.transfer == transfer && p.epoch == epoch)
        // `lapse` comes with the next tick.
        .filter(|a| now_micros(ctx) < a.until_micros)
        .ok_or(no_right)?;
    if inputs.len() > MAX_UNANSWERED {
        return Err(format!("more than {MAX_UNANSWERED} inputs"));
    }
    let (entity_id, player) = (p.entity_id, p.owner_identity);
    let own = ctx.db.own_player().entity_id().find(entity_id);
    let yaw = own.ok_or("own row missing")?.yaw;
    p.session = Some(conn);
    ctx.db.player().entity_id().update(p);
    go_online(ctx, entity_id, yaw);
    ctx.db.arrival().entity_id().delete(arrival.entity_id);
    set_connected(ctx, entity_id, connected)?;
    queue_inputs(ctx, entity_id, epoch, epoch, inputs, true);
    ctx.db.taken_over().entity_id().delete(entity_id);
    ctx.db.taken_over().insert(TakenOver {
        entity_id,
        player,
        transfer,
    });
    log(ctx, Happened::TakenOver, player, transfer);
    Ok(())
}

/// Whether there is anybody for [`input_applied`].
pub fn waits_for_inputs(ctx: &ReducerContext) -> bool {
    ctx.db.taken_over().count() > 0
}

/// The movement tick applied an input of this player.
pub fn input_applied(ctx: &ReducerContext, entity_id: u64) {
    if let Some(taken) = ctx.db.taken_over().entity_id().find(entity_id) {
        ctx.db.taken_over().entity_id().delete(entity_id);
        log(ctx, Happened::FirstInput, taken.player, taken.transfer);
    }
}

/// Players whose client did not come are offline.
fn lapse(ctx: &ReducerContext, now: i64) {
    let over: Vec<Arrival> = ctx
        .db
        .arrival()
        .iter()
        .filter(|a| a.until_micros <= now)
        .collect();
    for arrival in over {
        ctx.db.arrival().entity_id().delete(arrival.entity_id);
        keep_place(ctx, arrival.entity_id);
        log(ctx, Happened::Lapsed, arrival.player, arrival.transfer);
    }
}

/// A `transit` row without a call is one whose result reducer failed: the call is gone, and no
/// other result comes.
fn ask_for_lost_results(ctx: &ReducerContext) {
    for transit in ctx.db.transit().iter() {
        let id = transit.transfer;
        let calls = ctx.db.admit_outbox().transfer().filter(id).count()
            + ctx.db.ask_outbox().transfer().filter(id).count();
        let to = ctx.db.zone().zone_id().find(transit.to_zone);
        if let Some(to) = to.filter(|_| calls == 0) {
            ctx.db.ask_outbox().insert(AskOutbox {
                msg_id: 0,
                target: neighbour::Identity(to.database),
                transfer: id,
            });
        }
    }
}

/// Places that nobody came back to, and the log of transfers that ended long ago.
fn forget(ctx: &ReducerContext, tick: u64, now: i64) {
    let places: Vec<u64> = ctx
        .db
        .keeps_place()
        .iter()
        .filter(|place| place.until_micros <= now)
        .map(|place| place.entity_id)
        .collect();
    for entity_id in places {
        ctx.db.keeps_place().entity_id().delete(entity_id);
    }
    let Some(old) = tick.checked_sub(LOG_TICKS) else {
        return;
    };
    let table = ctx.db.handoff_log();
    let is_over = |row: &HandoffLog| {
        // The zone that let them go knows the end when its id is not in `admitted` any more.
        row.transfer == 0
            || ctx.db.transit().transfer().find(row.transfer).is_none()
                && ctx.db.admitted().transfer().find(row.transfer).is_none()
                && table.transfer().filter(row.transfer).all(|r| r.tick <= old)
    };
    let over: Vec<u64> = (table.tick().filter(..=old))
        .filter(is_over)
        .map(|row| row.id)
        .collect();
    for id in over {
        table.id().delete(id);
    }
}

// ---------------------------------------------------------------------------
// For the owner
// ---------------------------------------------------------------------------

/// How many players may be in this zone. Whoever is there stays.
#[reducer]
pub fn set_player_limit(ctx: &ReducerContext, players: u32) -> Result<(), String> {
    require_owner(ctx)?;
    let mut config = ctx.db.config().id().find(0).ok_or("config row missing")?;
    config.player_limit = players;
    ctx.db.config().id().update(config);
    Ok(())
}

/// For tests: while it is on, every reducer that gets the result of a handoff fails. So a
/// player stays in transit, with the new zone having admitted or refused them.
#[reducer]
pub fn dev_fail_results(ctx: &ReducerContext, on: bool) -> Result<(), String> {
    require_owner(ctx)?;
    ctx.db.failing_results().id().delete(0);
    if on {
        ctx.db.failing_results().insert(FailingResults { id: 0 });
    }
    Ok(())
}

fn results_work(ctx: &ReducerContext) -> Result<(), String> {
    match ctx.db.failing_results().count() {
        0 => Ok(()),
        _ => Err("results fail now, for a test".into()),
    }
}
