# M5 World Identity & Session Contract

**Status:** in force since M5, and changed for many zones by M17.2 (2026-12-30).
**Rule:** a change of identity edits this document first, and the code after it.

What M17.2 wrote down for the tasks after it is marked with the task that builds it. The
decisions behind it are in [ADR 0006](../adr/0006-zone-databases-and-handoff.md), named here by
number.

This contract defines *identity*: how a thing on the server and a thing on a
client are known to be the same thing, across frames, subscriptions, zone
changes, disconnects, respawns, and handoffs between zones. Everything here is
normative; "MUST/NEVER" is meant literally.

---

## 1. Entity identity

### 1.1 The identity tuple

Every replicated entity is identified by:

```
(zone_id: u32, entity_id: u64, generation: u32)
```

It is `NetId` in `game_shared`, and names a row of one database.

- **`zone_id`** — the number of the zone, and so of the database (§ 9). A world of one
  zone has the number `0`. Clients MUST have it in every structure that is keyed
  by `entity_id`: two zones give out the same `entity_id`s.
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

**An actor** is who that is, whichever zone has them. `ActorRef` in `game_shared` is
`Player { character_id, generation }` or `Npc(NetId)`, because an NPC never leaves its
zone. What outlives a handoff is keyed by it: proxies, targets, the HUD.
`NetId` is for the rows of one connection and for calls to its server.

### 1.2 Allocation

- The allocator is a singleton counter row; `alloc_entity_id()` is a helper
  inside the module, called only from reducers (transactional, so no races).
- Nothing client-side ever allocates or proposes an `entity_id`.

### 1.3 `character_id` — the persistence key

- Each account owns one `character_id: u64` (exactly one character),
  allocated from the same counter style but a separate sequence.
- Only the zone with the world's spawn point, the **start zone**, gives out the
  numbers of real characters, from 1 (decision 6). Those are below 2^48.
- `character_id` is the ONLY key that persistence, social features, or
  zones among each other may use for a player. `entity_id` is a *runtime* handle:
  a handoff gives a new one, and `character_id` travels unchanged.
- **Characters for tests**, which any zone makes (§ 4.2), have numbers of that zone's
  own: `(zone_id + 1) << 48 | n`. So they are nobody else's in another zone, and are
  told from real ones.
- Corollary: nothing durable may be keyed by `entity_id`.

## 2. Client-side identity

### 2.1 Proxies and `NetIndex`

- Replicated entities exist client-side as **proxy entities** in the hecs
  world, created and destroyed ONLY by the replication system. They are
  never created by scene load and NEVER serialized into `.scene` files
  (guard: proxies carry a `NetProxy` component; the scene serializer skips
  entities that have it).
- A `NetIndex` maps `ActorRef → hecs::Entity`, and holds the `NetId` of the row
  that the proxy shows. `NetProxy` has the `ActorRef`.
- Any incoming sample or event of an actor who is not
  currently live in `NetIndex`, or from another row than the one shown, is dropped
  silently. This single rule kills
  the apply-after-despawn and stale-generation bug classes.
- **Local-player exclusion**: the client's own `player` row (identified by
  `owner_identity == local Identity`) is NEVER proxied. The cache-diff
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
- **Respawn (same logical entity — players)**: an **update** of the
  existing row in one transaction: `generation += 1`, position reset to
  spawn point. The row never vanishes and NO tombstone is written — the
  generation bump on a live row is itself the "previous incarnation ended"
  signal (see 3.2). `entity_id` (the PK) never changes.
- **Despawn (destruction — NPCs and future kinds)**: the reducer MUST, in
  one transaction, upsert the tombstone (see below) and delete the entity
  row. Both or neither. A destroyed logical entity never returns; a
  "respawned NPC" is a new logical entity with a fresh `entity_id`.
- **Tombstone table**: `tombstone { entity_id (PK), generation,
  despawned_at }`, **upserted** on despawn — repeated deaths of the same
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

When the cache-diff (plan D3) finds a proxy whose row has vanished, with
proxy generation `g`:

- evidence exists for its row's `(zone_id, entity_id)` with `generation >= g` →
  **destroyed**: despawn the proxy, destruction effects allowed.
- otherwise → **out of scope** (left my near-ring subscription): despawn the
  proxy, no destruction effects. (An older-generation tombstone does NOT
  classify a newer incarnation as destroyed.)

When the diff finds a *live* row whose `generation` differs from the
proxy's: treat as despawn (no effects) + fresh spawn — reset the proxy
in place (new `NetIndex` entry, cleared interpolation buffer, snap).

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
- Every reconnect presents the stored token (`with_token`), so the
  SpacetimeDB `Identity` — and therefore the `account` row, `character_id`,
  and owned player row — survive client restarts. **This is the reconnect
  guarantee**; without it "no duplicate entities" is unachievable.
- Invalid/expired/rejected token: delete the stored token, connect fresh
  (new Identity ⇒ new account), log a prominent warning. Account recovery
  is out of scope.
- "Log out / reset identity" (dev tooling): delete the credentials file.

### 4.2 Accounts

- `account { identity (PK), character_id, name, created_at }` is created by the first
  `enter_world` of an Identity, and only in the start zone. Connecting creates nothing, for a
  client or for a database that calls: a client also connects to zones that it only looks
  into. In any other zone `enter_world` without an account is refused, and says where new
  players start. The account travels with the player (M17.4), so that they can log in again where
  they are.
- Until M17.4, `dev_new_character`, for tests, makes the caller an account in the zone
  it is called in, with a number of that zone's own (§ 1.3). It changes nothing for whoever
  has one there.
- `name` defaults to
  `"Player-" + short hash of identity`; `enter_world` MAY carry an optional
  name claim (no uniqueness enforcement in M5; polish deferred to M9).

### 4.3 Sessions — logical revocation, not "kick"

SpacetimeDB has no reducer API to forcibly terminate another
`ConnectionId`, and identity-only auth would let a stale connection of the
same Identity keep acting. Sessions are therefore **logically revoked**:

- **One active session per Identity.** The player row stores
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

Every client-callable, player-affecting reducer (`enter_world`,
`submit_inputs`, future actions) MUST verify **both**:

1. `ctx.sender == player.owner_identity` (ownership), and
2. `ctx.connection_id == player.session` (active session)

and silently reject otherwise (exception: `enter_world` may *install* the
session per 4.5). Identity alone is insufficient — a revoked connection
shares the Identity. NPCs have no owner; only scheduled reducers mutate
them.

### 4.5 `enter_world` lifecycle guards

- Table constraints make duplicates structurally impossible:
  `player.owner_identity` and `player.character_id` are `#[unique]`
  columns — a second player row for the same account cannot exist.
- First call for an account: creates the player row (spawn point,
  `generation = 1`, `epoch = 1`), installs `session = ctx.connection_id`.
- Subsequent calls: if the row exists, `enter_world` installs the caller
  as the active session (revoking any previous, per 4.3) and bumps
  `epoch`. **Idempotency**: if `session` already equals
  `ctx.connection_id`, the call is a no-op (no epoch bump, no state
  change) — a retried/duplicated `enter_world` from the live connection
  cannot desync the epoch.
- A revoked (non-session) connection calling `enter_world` re-takes the
  session (that is the reconnect path — last-wins by design). Any other
  reducer from a revoked connection is rejected per 4.4.
- **After a handoff the client calls `take_over`** and not `enter_world` (M17.4, decision 4). It
  has to name the transfer id and the `epoch` that came along, and installs
  `session` without a new `epoch`, so that the numbers of the inputs go on. It works once, for the
  Identity the transfer is for, and changes nothing before the player is there. If
  `enter_world` came first, that session stays and `take_over` is refused.

## 5. Input identity: epoch + sequence

- Three rows make a player since M13.3, all under its `entity_id` and all
  written in the same transaction when they change together: `player` (who it
  is, `session`, `epoch`, hp, cell), `player_pos` (where it is, for everybody
  near) and `own_player` (exact motion state and `last_applied_seq`, for its
  owner).
- The number seen last is that of the newest queued input, or
  `last_applied_seq` when none is queued. A teleport or a death empties the
  queue, so the numbers dropped with it count as new again.
- A non-idempotent `enter_world` (4.5) increments `epoch`, empties the queue
  and resets `last_applied_seq` to 0. The client learns its current `epoch` from its
  own `player` row after the snapshot applies, and MUST NOT send input
  before then.
- Client stamps each `ClientInput` with `(epoch, seq)`, `seq` starting at 1
  and strictly increasing within the session. The server accepts iff
  `epoch` matches the row AND `seq` is above the number seen last; an accepted
  input is queued. Everything else (stale, duplicate, wrong-epoch)
  is dropped silently — never an error, never a disconnect, and without
  effect on the other inputs of the same call.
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
- **Handoff to another zone** (M17.4, decisions 1 to 6). The new zone gives the player a new
  `entity_id` under its own `zone_id`. Everything that belongs to the character goes along
  and goes on: `character_id`, the account and its name, `generation`, `epoch` and the last
  applied input. So an old sample or input counts for nothing in either zone, and no life of a
  character has the same `(character_id, generation)` as another.
- **No system may assume that an `entity_id` is stable over a handoff, and no durable state
  may key on it** (§ 1.3).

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
8. Nothing durable is keyed by `entity_id` (grep-auditable: persistence
   code touches `character_id` only).
9. No two zones give out the same `NetId` or the same `character_id` (§ 1.1, § 1.3).
10. Connecting to a zone changes nothing in it (§ 4.2).
11. Two databases with the same world hash have the same collision wherever both have any
    (§ 9.3).

## 9. Zones

### 9.1 Which zone a database is

- The table `zone` lists every zone of the world and is the same in every database:
  `zone_id`, the database's name and `Identity`, its cells, its spawn point, its neighbours, and
  whether it is the start zone. Two zones are neighbours if a cell of one
  touches a cell of the other, a corner included. A world of one zone has one row.
- `config.zone_id` says which of them this database is. It is public, because a client needs it
  for every `NetId`.
- Only the owner writes both, together with the collision, in one transaction (`use_world`).
  Until that has happened once, a database lets nobody in.
- A reducer that is meant for a neighbour accepts only the `Identity` of a database that `zone`
  lists as a neighbour.

### 9.2 What a zone holds

A zone holds the collision of its **area**: its own cells, and the **margin**, every
cell that touches one of them, a corner included. Wherever the world has no cell, it holds nothing
there, and that edge is a wall as everywhere. `area` in `game_shared` is the one place that says
so, for the server and for its clients.

### 9.3 How it names its part of the world

A client compares the `collision_hash` of the whole world with its own (M6), while a zone
has only a part. So that this one number is enough:

- `use_world` gets the **list** of the whole world, a place and a content hash for each cell,
  and the zones. It does not get a hash, nor which part is this zone's.
- The module makes both itself: the world's hash from the list, by the function that the client
  uses, and the zone's part as the lines of the list that lie in its area. It checks that it has
  every cell of that part, and that each is for the place the list says.
- So a zone cannot name one world and hold a cell of another one, and a client that has the same
  hash knows without asking which cells the zone has: its own, inside the zone's area.

Rejected: a hash for each part. The client would need one for every zone it connects to, and
two zones could still be of two worlds.
