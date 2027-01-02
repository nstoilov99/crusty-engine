# ADR 0006 — One database for each zone, and how a player gets from one to the next

**Status:** accepted (2026-12-28) with the plan of M17, after three rounds of council review.
All of them are built (M17.1 to M17.6); M17.7 in [the roadmap](../roadmap/ROADMAP.md) measures the whole. What building them changed is marked in the text.

## Context

One SpacetimeDB database is proven for 250 players in one area at 20 Hz (M13). The goal is
thousands in one world without a border that a player notices. So the world is split into zones,
each with a database of its own, all from the same module.

It builds on ADR-014 in [`DECISIONS.md`](../DECISIONS.md), which chose SpacetimeDB and left the
zones open.

Databases commit independently, and can only send each other calls. How those behave is in
[`KNOWLEDGE.md`](../KNOWLEDGE.md) ▸ Inter-database Call Gotchas (M17). The three facts that decide
most: a call runs exactly once but cannot be taken back; its result is delivered once and never
again if the reducer for it fails; and some 900 calls a second are far too few to copy movement.

## Decision

1. **A handoff is one call, and its result ends it.** In one transaction the old zone writes a
   `transit` row with the transfer id and queues `admit_player` with everything the player is.
   While that row exists the player cannot be moved, hit or logged in there, nor act, nor come
   back on the list by a restart. The new zone inserts the player. The result deletes the old rows
   (committed), or only the `transit` row (rolled back): the player goes on, or is offline if the
   client left. Rejected: a timer in the old zone that rolls back. The call may still arrive after
   it, and then there are two players.
2. **A result that got lost is asked for.** Each second a zone looks for a `transit` row whose
   call is gone, and asks the other zone by transfer id, unless its last question about it still
   waits. Only the answer that the id is unknown rolls back; after any other error it asks again.
   So the new zone keeps the ids it admitted in a table `admitted`. An id is a number that the old
   zone counts up in a table, so that no restart uses one twice, together with that zone's own
   number. The message of decision 3 names the oldest transfer that is still open, or the next id
   if none is, and only ids of that zone from before it are deleted, however long that takes. The
   new zone refuses anybody whose player or `transit` row it still has. A result or an answer acts
   on its own transfer only.
3. **A border closes when the neighbour is full or silent.** The new zone refuses a handoff older
   than 2 s, so a player is never moved long after the fact. Each second a zone tells each
   neighbour how many players it has and which of its transfers to that neighbour is the oldest
   still open. This goes through an outbox of its own, so that handoffs do not hold it up, and
   only when the last such call is gone from it. A call that is gone was answered, whatever became
   of its result reducer. If the last one that is gone was sent more than 2 s ago, the border is
   closed. It is also closed for a player whose client has not told its zone that it is connected
   to that neighbour. A closed border is a wall 3 m outside, a metre before the line where players
   are handed over: the `border` table shows it, and the shared movement code stops the player
   there on both sides. No handoff starts across a closed border. Whoever is already beyond the
   wall is not pulled back, but gets no further than the line of the handoff. After a rollback at
   an open border the player walks on and is not offered again for 1 s.
   *Changed 2027-01-01 (M17.4):* a zone tells for how many more players it has room, and not how
   many it has, so only it has to know its limit. `border` says only open or closed, and so changes
   seldom: every client of the zone gets each change. The wall is inside the step and not after it,
   or a player who slides along it would hang in the air or stand in a slope.
   *Changed 2027-01-01 (M17.5):* `border` also says why it is closed, full or silent, so that the
   client can tell the player.
4. **`epoch` and the input numbers travel along,** and the client keeps predicting. When it sees
   its player in the new zone, it calls `take_over`, which brings every input without an answer,
   up to the 40 that it keeps, and all of them are queued and applied in order, past the queue's
   usual limit of 8. What is lost beyond 40 counts as position error. The new zone does not step
   the player before that. A player whose client does not come within 2 s is offline. If the
   `transit` row goes and the player is still in the old zone, that was a rollback, and the client
   does the same there.
   *Changed 2027-01-01 (M17.4):* a row in the public table `arrival` says that a zone waits for
   the client, after an admission and after a rollback. The client may never see the `transit` row,
   because both can come and go between two of its frames.
5. **A border has 4 m of play:** a player is handed over that far outside, so walking along it
   does not bounce. A zone therefore has the collision of its own cells and of a **margin** of one
   cell around them, whose outer edge is always a wall. People of two zones stand in the same
   strip, so the client asks each zone for all cells of its **near ring** (3 × 3) that lie in the
   zone's cells or margin, not only for those it owns.
   *Added 2026-12-30 (M17.2):* a zone is given the list of the whole world's cells, and works out
   both the world's hash and its own part of it, so clients still compare one number
   ([identity contract](../roadmap/M5-WORLD-IDENTITY-CONTRACT.md), § 9.3). Missing collision is a
   hole and not a wall, so the wall at the outer edge has to be built, with that of decision 3
   (M17.4).
6. **The zone that a player left remembers where they went** (`moved_to`), written with the
   committed result and deleted only when the player comes back. A client that starts asks the
   zone it was in last, or the one with the world's spawn point, and follows. Only the zone with
   the world's spawn point makes new accounts and gives out `character_id`, in `enter_world` and
   no longer when somebody connects. The account travels with the player, so that they can log in
   again in the zone they are in. Rejected: a database that lists all players. It would be one
   more write for each handoff, and nobody could play without it.
7. **The client is connected to its neighbours before it crosses,** and reads the players of each
   zone from that zone. Rejected: copying players at the border into the neighbour. At 20 Hz that
   is far more than calls between databases carry. The price: somebody beyond a border appears at
   about 120 m, where on this side it is about 190 m.
8. **Players respawn in the zone they died in,** which has a spawn point of its own, and the
   world's moves away from the corner. So respawning is no handoff.
9. **Only the zone that has a player decides whether that player is hit.** The caster's zone
   checks the caster, takes the cost and sends the attack to the neighbour. An attack has an id
   that travels with the players it hit, so none is hit twice, and is dropped if it was under way
   for 1 s. The price: whoever is just in transit is missed, a hit that the other zone refuses
   costs mana and cooldown, and a bolt can hit two people of different zones who stand about a
   metre apart.
   *Changed 2027-01-02 (M17.6). The price, compared with a fight in one zone: an attack at somebody in another zone costs even if that zone
   refuses it, and a bolt can hit a second person of another zone, mostly within two ticks of flight, 3 m for a Firebolt. Who is in transit is no longer missed.*
   - **Nobody is safe by crossing.** In transit still nobody is hit. But whoever is admitted, or rolled
     back, is tested there against what got to that place since they were let go: the steps of the
     bolts there, and the Novas that the zone they left had not heard of. And they can be hit from then on, before their client is there, or a
     client could make its player safe by taking its time.
   - **What is done with a player goes along with them,** for 4 s: each attack that hit them, and each Nova
     that their zone has heard of, hit or not. No other zone looks at it again.
   - **An attack at somebody in transit waits** until the call to the next zone has run, and follows them there
     or hits them here. So it cannot get there before them.
   - **A bolt flies in steps of 50 ms counted from its launch,** so step n is the same place in every
     zone. Each zone gives a copy to those it comes near to, before it flies on itself, and who ends it
     tells them in which step. They fly theirs up to that step: somebody of theirs may stand nearer. If the bolt
     hit somebody, they fly the last two steps before it only. If two zones know of a hit, the first step counts.
   - **Until that is heard, a bolt can hit a second person in the other zone.** The two are farther apart if the calls between the zones are late.
   - **A bolt that goes to another zone keeps the numbers of its first zone, as they were when the other one got its copy.** One that stays
     in its zone takes the newest at the hit, as before (ADR 0008).
   - **What is more than 1 s late does nothing:** an attack, a copy of a bolt, and a bolt in a zone that
     stood still for so long.
   - **The range of an ability is at most 47 m:** a zone has the ground for 64 m beyond its border, and
     somebody can stand 17 m outside, after a rollback. There is a wall, as at a closed border.
10. **SpacetimeDB is upgraded first,** to a release with several calls under way. On 2.19.0 the last
    of 50 small calls queued at once arrives after 0.06 s, so a handoff starts with a call for each
    player; the gate measures whole handoffs. A call for several players would need one result for
    each of them, and so another decision than 1 and 2.

## Consequences

- All zones have to run on one SpacetimeDB server or cluster.
- `realm_id` in the identity contract becomes `zone_id`, the zone's number. A player keeps
  `character_id`, `generation` and `epoch` in every zone and gets a new `entity_id` in each.
- A world of one zone works as before, without a neighbour and without handoffs.
- What a player can notice is listed as *the price* in decisions 7 and 9.
