# M5 World Identity & Session Contract

**Status:** in force since M5, and changed for many zones by M17.2 (2026-12-30).
**Rule:** a change of identity edits this document first, and the code after it.

What M17.2 wrote down for the tasks after it is marked with the task that builds it. The
decisions behind it are in [ADR 0006](../adr/0006-zone-databases-and-handoff.md): "ADR decision 4"
is the fourth there.

This contract defines *identity*: how a thing on the server and a thing on a
client are known to be the same thing, across frames, subscriptions, cell
changes, disconnects, respawns, and handoffs between zones. Everything here is
normative; "MUST/NEVER" is meant literally.

---

## 1. Entity identity

### 1.1 The identity tuple

Every replicated entity is identified by:

```
(zone_id: u32, entity_id: u64, generation: u32)
```

It is `NetId` in `game_shared`, and names one life of a row of one database. The row itself is
`(zone_id, entity_id)`.

- **`zone_id`** — the number of the zone, and so of the database (§ 9), below 65535, so that
  `test_character_id` (§ 1.3) fits into 64 bits. The start zone (§ 1.3) is `0`, in a world of one
  zone too. The number of a database never changes. Clients MUST have it in every structure that is
  keyed by `entity_id`: two zones give out the same `entity_id`s.
- **`entity_id`** — allocated by a single, database-wide, monotonically
  increasing `u64` counter. One namespace for **all** replicated kinds
  (players, NPCs, later projectiles/drops). IDs are NEVER reused; the
  counter never resets (persisted in a singleton row, survives module
  updates). At 1M allocations/s a u64 lasts >500k years — wrap handling is
  explicitly out of contract.
- **`generation`** — increments each time the *same logical entity*
  respawns. A player keeps their `entity_id` for as long as they are in a zone;
  death + respawn bumps `generation`, which counts for the character and goes
  along into another zone (§ 6). Purpose: a state sample or event
  stamped with an old generation can NEVER attach to the successor
  incarnation. Starts at 1.

Rule of thumb: `entity_id` answers "which entity", `generation` answers
"which life of it".

**An actor** is a player or an NPC, whichever zone has them. Two types in `game_shared` name one:

- `ActorId` is who: `Player(character_id)` or `Npc { zone_id, entity_id }`, because an NPC never
  leaves its zone. Proxies are keyed by it, so two rows of one player are never two people, also
  when they are of two lives.
- `ActorRef` is an `ActorId` and a `generation`, so one life of them. A target is one, in the HUD
  and in calls that name somebody (M17.6).

`NetId` is for the rows of one connection. A bare `entity_id` names a row
only in calls to the zone one plays in, and never one of a neighbour. A call that names a player
also says in which zone the client sees them (`Target`, M17.6). That is a hint where to look first, and decides
nothing: who is meant is the `ActorRef`. If that zone has them no more, it sends the attack on to where
they went. An attack at another life of somebody does nothing.

**A projectile** is no actor. Its row is named by its **attack id**, and is simply deleted when it hits
or ends. The zone of the caster makes that number, with its own in it, so no two zones give out the
same. Rows of one shot in several zones (M17.6) have it in common: the client draws one bolt, by the row
of the zone that owns the place where it is. Who shot it is known to the zones by `character_id`, and
no public row says it. What a client draws for it is no proxy: §§ 2 and 3 are about actors.

### 1.2 Allocation

- The allocator is a singleton counter row; `alloc_entity_id()` is a helper
  inside the module, called only from reducers (transactional, so no races).
- Nothing client-side ever allocates or proposes an `entity_id`.

### 1.3 `character_id` — the persistence key

- Each account owns one `character_id: u64` (exactly one character),
  allocated from the same counter style but a separate sequence.
- Only the **start zone**, where new players begin, gives out the
  numbers of real characters, from 1 (ADR decision 6). Those are below 2^48.
- `character_id` is the ONLY key by which anything that outlives a stay in one database, social
  features, or zones among each other may refer to a character. (Who *owns* one is the `Identity`.)
  `entity_id` is a *runtime* handle: a handoff gives a new one, and `character_id` travels unchanged.
- **Characters for tests** (§ 4.2, and the offline players that `server-gate` makes) have numbers of
  their zone's own: `(zone_id + 1) << 48 | n`, with `n` from 1 and below 2^48, made by
  `test_character_id` in `game_shared` and nowhere else. So they are nobody else's in another zone,
  and are told from real ones.
- Corollary: nothing that outlives a stay in one database may be keyed by `entity_id`. The rows of
  a player are keyed by it inside one, and a handoff makes new ones.

## 2. Client-side identity

### 2.1 Proxies and `NetIndex`

- Players and NPCs of the server exist client-side as **proxy entities** in the hecs
  world, created and destroyed ONLY by the replication system. They are
  never created by scene load and NEVER serialized into `.scene` files
  (guard: proxies carry a `NetProxy` component; the scene serializer skips
  entities that have it).
- A `NetIndex` maps `ActorId → hecs::Entity`, and holds the `NetId` of the row
  that the proxy shows. `NetProxy` has the `ActorRef`.
- Around a handoff two zones can have a row of one player (M17.5). Over all connections the client
  shows one: that with the higher `handoffs` (§ 6), then the higher `generation`, then
  full detail before a far row. When that becomes another row, the proxy stays and shows the other,
  and with another `generation` it is reset (§ 3.2).
  It never goes back to a row with fewer `handoffs` than the one shown last, also when that one
  is gone.
- Any incoming sample or event of an actor who is not
  currently live in `NetIndex`, or from another row than the one shown, is dropped
  silently. This single rule kills
  the apply-after-despawn and stale-generation bug classes.
- **Local-player exclusion**: the client's own player is the `player` row with
  `owner_identity == local Identity` in the zone it plays in. That row is NEVER proxied, nor is any
  row, full or far and from any zone, with the same `character_id`. (A login for tests can have
  another character in the next zone, and that is somebody else.) The cache-diff
  skips it; instead it is *bound* to the pre-existing local player entity
  (which input drives directly in M5). The binding is registered in
  `NetIndex` like any other entry so generation/epoch rules apply
  uniformly. On snapshot apply after reconnect, and on a generation bump
  (respawn), the local entity snaps to the row's state. Without this
  exclusion the naïve diff would spawn a second "me" — that is a contract
  violation, not an edge case.

### 2.2 Derived `EntityGuid`

- World/static entities keep their manifest-derived `EntityGuid` (M4,
  ADR-013) — unchanged by this contract.
- Proxies get `EntityGuid = uuid_v5(NET_PROXY_NS, name)` where
  `NET_PROXY_NS = 7d9c4b62-3f1a-4e08-9b5d-2c8a61f0e4d3` (constant in
  `game_shared::net`) and `name` is the `ActorRef`, all numbers little-endian: of an
  NPC 16 bytes, `zone_id (4) ‖ entity_id (8) ‖ generation (4)`, and of a player 12,
  `character_id (8) ‖ generation (4)`, so that a player keeps it over a handoff.
  Fully deterministic and identical across clients;
  collision-*resistant* against manifest GUIDs (distinct namespace) — so
  debug overlays and editor tooling treat proxies uniformly.
- The derived GUID is NEVER authoritative and never sent over the wire; the
  `ActorRef` is the identity, the GUID is a projection of it.

## 3. Lifecycle: spawn, despawn, tombstones

### 3.1 Server-side

- **Spawn (new logical entity)**: a reducer inserts the entity row with a
  fresh `entity_id`, `generation = 1`.
- **Death (players and NPCs)**: the row stays, with `alive = false`, and the tombstone for its
  `generation` is upserted in the same transaction.
- **Respawn**: an **update** of that row in one transaction: `generation += 1` and a new position,
  for a player the zone's spawn point. `entity_id` (the PK) never changes. A respawning player also
  gets a new `epoch` (§ 5).
- **Despawn (the row goes for good)**: the reducer MUST, in one transaction, upsert the tombstone
  and delete the entity row. Both or neither. Such an entity never returns.
- **A handoff is no despawn** (M17.4): the old zone deletes the player's rows and writes no
  tombstone.
- **Tombstone table**: `tombstone { entity_id (PK), generation,
  despawned_at }`, **upserted** — repeated deaths of the same
  `entity_id` before GC keep the highest generation and latest timestamp.
- **Player disconnect is not despawn**: `client_disconnected` clears the
  session field; the player row persists (SpacetimeDB tables are the save
  system). The player entity simply stops moving. (Despawn-on-logout
  policies are gameplay decisions deferred past M5.)
- **Tombstone GC**: a scheduled reducer deletes tombstones older than
  `TOMBSTONE_TTL` (contract value: **5 minutes**). Because `entity_id`s are
  never reused, an expired tombstone can cause no ambiguity — a client that
  was gone longer than the TTL treats every unknown missing row identically
  (see 3.2), which is correct behavior after that long an absence.

### 3.2 Client-side interpretation

Tombstones live in the **permanent** subscription, and the client MUST
retain **local tombstone evidence**: every tombstone row insert/update
observed is recorded in a client-side map `(zone_id, entity_id) → (generation,
seen_at)`, pruned by `TOMBSTONE_TTL` locally. This map — not the cache
alone — feeds classification, so a pump that delivers destruction *and*
GC-deletion (or any callback-ordering quirk) before the next diff cannot
erase the evidence.

When the cache-diff (plan D3) finds a proxy whose row has vanished and no other connection has a
row of the same actor (§ 2.1), with proxy generation `g`:

- evidence exists for its row's `(zone_id, entity_id)` with `generation >= g` →
  **destroyed**: despawn the proxy, destruction effects allowed.
- otherwise → **out of scope** (left my near-ring subscription): despawn the
  proxy, no destruction effects. (An older-generation tombstone does NOT
  classify a newer incarnation as destroyed.) A player who may be under way to another zone is
  held first, because the old zone's delete can arrive before the new zone's row: for 5 s, where
  they were last seen, if that was at most 10 m from a border (M17.5).

When the diff finds a *live* row whose `generation` differs from the
proxy's: treat as despawn (no effects) + fresh spawn — reset the proxy
in place (new `ActorRef` and GUID, cleared interpolation buffer, snap).

Both vanish paths remove the proxy from `NetIndex`. In M5 the visible
difference is only debug-overlay tagging; the distinction exists because
M7 (death effects) and M8 (scope churn at scale) need it already correct.

## 4. Credentials, accounts, sessions

### 4.1 Token persistence

- On first successful connect, the SDK-issued auth token is persisted to
  `~/.spacetimedb_client_credentials/`, in a file for each server and world
  (plaintext, dev policy; production credential storage is explicitly
  out of scope). All zones of a world get the same login: one login is the same
  `Identity` in every database of a server, so the player is nobody else in the next zone.
  A world is named like the database of its start zone, so a login from before
  there were zones stays in use.
  A client that is told the world compares it with the name of the start zone's database before it
  enters, and leaves a database of another world.
- Every reconnect presents the stored token (`with_token`), so the
  SpacetimeDB `Identity` — and therefore the `account` row, `character_id`,
  and owned player row — survive client restarts. **This is the reconnect
  guarantee**; without it "no duplicate entities" is unachievable.
- Invalid/expired/rejected token: delete the stored token, connect fresh
  (new Identity ⇒ new account), log a prominent warning. Account recovery
  is out of scope. Only the connection to the zone one plays in may do that, or write the file at
  all. A neighbour that refuses the login is only not connected to.
- "Log out / reset identity" (dev tooling): delete the credentials file.

### 4.2 Accounts

- `account { identity (PK), character_id, name, created_at }` is created by the first
  `enter_world` of an Identity, and only in the start zone. Connecting creates nothing, for a
  client or for a database that calls: a client also connects to zones that it only looks
  into. In any other zone `enter_world` without an account is refused, with the start zone's
  database in the error's text. The account's row travels with the player (M17.4): the new zone gets
  it, so that they can log in again there, and the old one deletes it with the player's.
- Whoever wants to play in another zone, a bot too, begins in the start zone and is handed over.
  `dev_teleport` into a neighbour's cell is a handoff, for tests.
- `name` defaults to
  `"Player-" + short hash of identity`; `enter_world` MAY carry an optional
  name claim (no uniqueness enforcement in M5; polish deferred to M9).

### 4.3 Sessions — logical revocation, not "kick"

SpacetimeDB has no reducer API to forcibly terminate another
`ConnectionId`, and identity-only auth would let a stale connection of the
same Identity keep acting. Sessions are therefore **logically revoked**:

- **One active session per Identity** in a database, and in the whole world once there are handoffs
  (§ 6). The player row stores
  `session: Option<ConnectionId>`.
- `enter_world` (see 4.5) for an Identity whose
  player row already holds a live session **overwrites** `session` with the
  new `ConnectionId` (last-wins). The old connection is not closed by the
  server; it is *revoked*: every session-scoped reducer rejects it (4.4).
- **Session-replaced signal**: the revoked client observes its own `player`
  row's `session` change to a `ConnectionId` that is not its own (the row
  is in its permanent subscription). On seeing this it MUST stop sending,
  surface "session replaced on another connection", and disconnect itself.
- `client_disconnected` clears `session` ONLY if the disconnecting
  `ConnectionId` matches the stored one — a late disconnect callback from a
  revoked stale connection MUST NOT knock the new session offline.

### 4.4 Authorization: identity AND session

Every client-callable, player-affecting reducer (`submit_inputs`, future
actions) MUST verify **both**:

1. `ctx.sender == player.owner_identity` (ownership), and
2. `ctx.connection_id == player.session` (active session)

and silently reject otherwise. Only two reducers *install* a session, and so check the first and not
the second: `enter_world`, and `take_over` under the conditions of 4.5. Identity alone is
insufficient — a revoked connection shares the Identity. `attacks_from_neighbour` (M17.6) and the other calls
between zones are taken from the database of a neighbour only. NPCs have no owner: in the game, no
client's call changes one but through the rules of an ability. The `dev_` reducers and `despawn_npc`
are for tests and go before the game is public; those that change a player respect a handoff under
way (§ 6) like all others.

### 4.5 `enter_world` lifecycle guards

- Table constraints make duplicates structurally impossible:
  `player.owner_identity` and `player.character_id` are `#[unique]`
  columns — a second player row for the same account cannot exist.
- First call for an account: creates the player row (spawn point,
  `generation = 1`, `epoch = 1`), installs `session = ctx.connection_id`.
- It refuses everybody as long as the database has no collision (M17.1) or no abilities (M18.7).
- **Before anything else it looks where the character is** (M17.4). If the caller has a `transit` or
  a `moved_to` row here, it makes nothing, installs nothing and is refused; the client reads those
  rows and waits or follows. Without this, a login at the start zone after a handoff would make a
  second character.
- Subsequent calls: if the row exists, `enter_world` installs the caller
  as the active session (revoking any previous, per 4.3) and bumps
  `epoch`. **Idempotency**: if `session` already equals
  `ctx.connection_id`, the call is a no-op (no epoch bump, no state
  change) — a retried/duplicated `enter_world` from the live connection
  cannot desync the epoch.
- A revoked (non-session) connection calling `enter_world` re-takes the
  session (that is the reconnect path — last-wins by design). Any other
  reducer from a revoked connection is rejected per 4.4.
- **After a handoff the client calls `take_over`** and not `enter_world` (M17.4, ADR decision 4), in the
  zone that has the player then: the new one, or after a rollback the old one.
  - When the handoff starts, the old zone empties `session` and the input queue, and remembers the
    connection only to notice that it ends. The client still has every input without an answer.
    The player's other rows stay as they were before the step that took them over the border: after
    a rollback they are there, and the client sends the inputs since then again.
  - The admission, or the rollback, gives the player's row the **right** to one `take_over`, for this
    transfer id, this `epoch` and this Identity. Until it is used nobody steps the player, in the old
    zone after a rollback either. A `take_over` that works uses it up. It ends without one 2 s after
    the admission or the rollback, when the player goes offline, and when `enter_world` installs a
    session: whoever logged in later keeps the player. Without the right, `take_over` is refused and
    changes nothing. The right is a row of the public table `arrival`, which the client asks for like
    its `own_player`: by it, it knows which zone has its player.
  - It installs `session` and leaves `epoch` as it is, so that the numbers of the inputs go on.
  - It brings the inputs without an answer (§ 5), and the zones that the client is connected to (M17.5).
  - From the start of the handoff to `take_over` no row of the player has a `session`, so an ordinary
    input that comes late is refused. For the client that is being handed over this does not mean
    "session replaced" (4.3).

## 5. Input identity: epoch + sequence

- Three rows make a player since M13.3, all under its `entity_id` and all
  written in the same transaction when they change together: `player` (who it
  is, `session`, `epoch`, hp, cell), `player_pos` (where it is, for everybody
  near) and `own_player` (exact motion state and `last_applied_seq`, for its
  owner).
- The number seen last is that of the newest queued input, or
  `last_applied_seq` when none is queued. A teleport or a death empties the
  queue, so the numbers dropped with it count as new again.
- A non-idempotent `enter_world` (4.5) and a respawn increment `epoch`, empty the queue
  and reset `last_applied_seq` to 0. The client learns its current `epoch` from its
  own `player` row after the snapshot applies, and MUST NOT send input
  before then.
- Client stamps each `ClientInput` with `(epoch, seq)`, `seq` starting at 1
  and strictly increasing within the session. The server accepts iff
  `epoch` matches the row AND `seq` is above the number seen last; an accepted
  input is queued. Everything else (stale, duplicate, wrong-epoch)
  is dropped silently — never an error, never a disconnect, and without
  effect on the other inputs of the same call.
- `take_over` (M17.4) brings every input that has no answer, at most the 40 that the client keeps
  (`MAX_UNANSWERED` in `game_shared`, so that the server refuses more).
  Those above the `last_applied_seq` that came along are queued, past the queue's usual limit of 8,
  and `submit_inputs` after it must not push them out. From the admission on, the client ignores what
  the old zone still answers.
- Gaps are legal (client coalesces). `u32` cannot wrap at ≤20 Hz within any
  plausible session; wrap is out of contract.
- Replication of `player.epoch` and `own_player.last_applied_seq` IS the
  ack, together with the motion state in `own_player`.
- A failed reducer call client-side is dropped, not retried; the next
  input supersedes it.

## 6. Changing cell, and changing zone

- **Cell change:** within one database. The subscription's scope changes; identity does not.
  `entity_id`, `generation`, `epoch` all survive; the proxy set on other
  clients changes purely through subscription diffs.
- **Handoff to another zone** (M17.4, ADR decisions 1 to 6). The new zone gives the player a new
  `entity_id` under its own `zone_id`. Everything that belongs to the character goes along
  and goes on: `character_id`, the account and its name, `generation`, `epoch`, the last
  applied input, and `handoffs: u32`, which the admission raises by one. `entity_coarse` has
  `character_id` (0 for an NPC), `generation` and `handoffs` too, so that a client knows who a far
  row is. So no life of a character has the same `(character_id, generation)` as another, and
  an old input is known by its number. An old *sample* has the same `ActorRef` as a new one: only
  its row (§ 2.1) tells them apart.
- **One zone decides about a character at any moment.** While the old zone has a `transit` row, its
  player rows are frozen: nothing moves, hits or logs in that player there. The admission's own
  transaction makes the new zone the one that decides. The old zone then deletes its rows and
  keeps `moved_to`, which goes in the transaction that admits the player back.
- **Hits over a handoff** (M17.6, ADR decision 9). The zone that decides about a character also decides
  whether they are hit: from the admission on, before `take_over` too. What hit them in the last 4 s goes
  along, by attack id, and so does each Nova that missed them, so nothing is done to them twice. The
  admission catches up on what got to where they stand while no zone could hit them.
- **Only onto the same ground.** The admission, and every other call that rests on a position, names
  the sender's world hash, and a zone with another one refuses it. A client that sees a neighbour's
  hash change is no longer connected to that neighbour for its own zone. Questions about a transfer
  that is already under way are answered whatever the hash.
- **Only to a neighbour** (§ 9.1). A test that wants a player further away goes in several steps.
- **The client takes the row that was handed over most often** for its player: as long as the old
  zone has not got its result, both zones have one. It plays in the zone of that row, and asks there
  for the player back with `take_over`. If the old zone's row stays the only one and has an
  `arrival`, that was a rollback.
- **No system may assume that an `entity_id` is stable over a handoff** (§ 1.3).

## 7. Recorded layout decisions (plan Open Questions)

1. **Client net code**: separate crate `game_client_net/` wrapping
   `spacetimedb-sdk` behind the `game_shared` `NetClient` trait.
   `game_client` depends on it unconditionally for now (compile-time cost
   only); feature-gating out of editor builds is deferred until it hurts.
2. **WASM sharing**: verified 2026-07-18 — `game_shared` compiles cleanly
   to `wasm32-unknown-unknown`. The server module depends on `game_shared`
   for constants (`PROTOCOL_VERSION`, `INPUT_SEND_HZ`, `TOMBSTONE_TTL`,
   grid math) and pure logic (epoch/seq acceptance, version check). Table
   row types remain module-local (they must derive SpacetimeDB traits and
   `game_shared` must stay backend-free); conversion happens inside
   reducers. Protocol structs use plain scalar/array fields so mirroring
   is field-for-field.
3. **Input send rate**: fixed constant `INPUT_SEND_HZ: u32 = 20` in
   `game_shared::net::schema`, independent of the server tick rate.
4. **Names**: auto-generated with optional claim in `enter_world` (§4.2);
   account polish deferred to M9.
5. **Tables**: `player` and `npc` stay separate (player-only columns:
   session, epoch, owner). The shared allocator (§1.2) already
   guarantees one ID namespace across both.

## 8. Invariants summary (test targets)

1. An `entity_id` is never reused (allocator monotonic, persisted).
2. A sample stamped `(id, gen)` never mutates an entity whose live
   generation differs.
3. Proxies never enter `.scene` files, and the client's own `player` row never
   produces a proxy (local-player exclusion, §2.1).
4. Destroyed vs out-of-scope is always distinguishable within
   `TOMBSTONE_TTL`, generation-aware, even if destruction and tombstone-GC
   arrive in one pump (local evidence map, §3.2).
5. A client restart with a valid token resumes the same account, player
   row, and position — zero duplicate entities after reconnect; `#[unique]`
   constraints (§4.5) make a duplicate player row unrepresentable.
6. A revoked stale connection can neither act (every session-scoped
   reducer rejects it, §4.4) nor take the live session offline with its
   late disconnect (§4.3).
7. Input with wrong epoch or non-increasing seq is provably ignored;
   repeated `enter_world` from the live connection does not bump the epoch
   (§4.5).
8. Nothing that outlives a stay in one database is keyed by `entity_id` (§ 1.3).
9. No two zones give out the same `NetId` or the same `character_id` (§ 1.1, § 1.3).
10. Connecting to a zone changes nothing in it (§ 4.2).
11. Two databases with the same world hash have the same collision wherever both have any
    (§ 9.3).
12. A zone never gets another database and never loses a cell (§ 9.1).
13. At most one zone lets a character act (§ 6), and no login makes a second real character (§ 4.5).
14. No attack hits a character twice, whatever zones both of them go through (§ 6).

## 9. Zones

### 9.1 Which zone a database is

- The public table `zone` lists every zone of the world: `zone_id`, the database's name and
  `Identity`, its own cells and its spawn point, which is on the ground. A world of one zone has
  one row. Net code reads the zones from there and not from the world manifest, because the same
  manifest can run as one zone.
- A database finds its own row by its own `Identity`. Nobody tells it which zone it is.
  `config.zone_id` is a copy of the result for clients, which need it for every `NetId`, and `None`
  before the first `use_world`.
- Two zones are **neighbours** if a cell of one touches a cell of the other, a corner included. That
  is worked out from the cells, not stored. A reducer that is meant for a neighbour accepts only the
  `Identity` of one.
- Only the owner writes the zones, together with the collision, in one transaction (`use_world`).
  Until that has happened once, a database lets nobody in. It is refused, and changes nothing, if
  - there is not exactly one zone `0`, a number is 65535 or more, or two zones have the same number,
    database, database name or cell;
  - this database is none of the zones;
  - a zone has a cell without collision, or a spawn point that is in none of its cells or less than 20.5 m
    from another zone, or not on ground;
  - a cell with collision is in no zone's part (§ 9.2): clients would walk on it and no server would;
  - a zone that was in the table is gone, has another database, or lacks a cell that it had. New cells
    and new zones may come. So a world of one zone cannot become one of four in the same databases,
    no player or NPC is left in a place that is no longer their zone's, and a zone's neighbours do
    not forget which transfers it had. Whoever wants another division takes another name for the
    world, or wipes all of it.
- **A world is wiped as a whole**, never one of its zones alone: the others would still know its
  players and transfers. `cargo xtask host --zones --wipe` does all.

### 9.2 What a zone holds

The world's list (§ 9.3) names every cell that has collision. That can be more than the zones own:
what lies on the last border of the world is also in the cell beyond it.

A zone holds the listed cells that lie in its **area**: its own cells, and the **margin**, every
place that touches one of them, a corner included. `area` in `game_shared` is the one function that
says so, for the server and for its clients.

**No collision is a hole, not a wall,** so the movement code that server and client share has the
walls (`border::Place` in `game_shared`, used by `motion::step_within`): one a metre before the margin's
outer edge, always, and that of ADR decision 3, 3 m outside the zone, where a border is closed. Cells
that are nobody's are no border: the world's own edge is the level's affair, as before there were
zones, and a world of one zone has no walls.

### 9.3 How it names its part of the world

A client compares the `collision_hash` of the whole world with its own (M6), while a zone
has only a part. So that this one number is enough:

- `use_world` gets the **list** of the whole world, a place and a content hash for each cell,
  and the zones. It does not get a hash, nor which part is this zone's.
- The module makes both itself: the world's hash from the list, by `collision_hash` in
  `game_shared`, which the client uses too, and the zone's part as the lines of the list that lie in
  its area. It refuses a list that has a place twice, a part of which it lacks a cell, and a cell
  that is made for another place than the list says.
- So a zone cannot name one world and hold a cell of another one, and a client that has the same
  hash knows without asking what a zone holds: those of the client's own cells that lie in the
  zone's area.

The hash says nothing about how the world is divided, also when a zone gets a cell that was in the
list already. So `use_world` compares the zones as well as the list, and puts both into use together.
A client connects to a neighbour only while both have the same hash and the same zones (M17.3).

The databases are filled one after the other, not in one transaction. Whoever fills them publishes
all first, collects their `Identity`s, gives every one the same zones and the same list, and reports
success only when all have accepted. Doing it again after a failure is safe.

Rejected: a hash for each part. The client would need one for every zone it connects to, and
two zones could still be of two worlds.
