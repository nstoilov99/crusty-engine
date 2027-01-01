# ADR 0009 — Hearth: where a probe's light comes from

**Status:** proposed (M20.2). The code of the spike is thrown away; it stays on the branch `m20-2-measure`, commit `@@COMMIT@@`.

## Context

Indirect light is two colours today, the same in a closed room and on a field. M20 replaces them by probes: points in the world that
know how much light arrives from every side. `ROADMAP.md` ▸ M20 has the gate. Open was where a probe's light comes from, and whether that
is right and fast enough.

Measured against the path tracer of M20.1 (`light_trace`), at 7, 9, 12, 15 and 17:30.

## Decision

1. **A probe is captured once and lit again and again.** When its cell loads, the CPU traces 64 rays from it, the same 64 directions for
   all, and keeps for each the distance, the normal and the colour of what it met (8 bytes). Each frame a compute pass lights a sixteenth
   of all probes: the sky where a ray met nothing, and elsewhere the sun and the light that the probes around that place have. So the
   light follows every hour and weather, and each round adds a bounce.
2. **The sun at a captured place is traced on the CPU, not looked up in the shadow map.** Each direction keeps in 4 bits how much of eight places around what it met
   the sun reaches. That is traced again when the sun has moved by 1 to 2 degrees: one ray where all eight agreed, all of them only at an edge.
3. **What arrives is kept as nine numbers for each colour** (spherical harmonics), in half floats, and six small ones: how much less of it arrives half a metre
   farther back, along each axis. 64 bytes in all.
4. **A place takes the eight probes around it, 3 cm off its surface, and leaves out those that do not see it:** if it lies more than 10 cm behind the
   plane of one of the three things that the probe met in the directions nearest to it. 50 cm for probes that are 4 m apart. Without any probe left there is no indirect light.
   The same rule holds for captured places; there it is worked out once, 8 bits for each.
5. **Probes are 1 m apart around what is built** and nearer than 32 m to the camera, in whole cells: from the ground to a metre above its top and a metre around it, with a ring of 2 m probes outside.
   2 m apart up to two cells away, and 4 m elsewhere, in three layers over the ground. "Built" is an entity of M20.1's list that stands more than a metre above the ground in that column. Nothing stands in a solid or within 2 cm of a surface.
6. **A table of blocks of 4 m finds them:** the number of the first probe, one bit for each of 64 places, and one for each cell that is filled.

## Numbers

| | Captured and relit | Baked for hours | Traced anew in each frame |
|---|---|---|---|
| Closed rooms, mean and worst point (at most 2% and 5%) | **0.000%, 0.00%** | the same | not worked out |
| Outdoors, sum (at most 10%) | **-1.2 to +1.5%** | and -8.5% at 7:30 from mixing keys 2 h apart, -23% at 3 h | 0 in the mean, with noise |
| Outdoors, points within 25% (at least 95%) | **95.5 to 97.6%** | 98% of those, 49% at 3 h | by the number of rays |
| Time on the RTX 5080 (at most 1.5 ms, 1.65 with the sky) | @@TIME@@ | sampling only | @@RAYS@@ |
| Memory on the GPU (at most 226 MB) | **164 MB** for 262,144 probes, 52 MB for 89,000 that arrive | less: 54 bytes for each key | 20 MB and the triangles |
| Bytes in the package | 0 | 12.6 million open-ground probes of the 8 km world × 54 bytes × 7 keys = 4.8 GB | 0 |
| A cell, one thread | @@CELL@@ | none at run time | none |
| The sun, weather, and a changed wall | every one | the stored sky only | every one |

The first column is measured; the other two are worked out, but for the error of mixing hours, which is measured.

What else was tried, each against the same reference:

| Tried | Result |
|---|---|
| The sun from the shadow map, as the lighting pass filters it | closed rooms up to **120% of outside** with the camera 100 m away, 7.7% at 30 m |
| One unfiltered look at it | none at 0 and 30 m, 62% at 100 m |
| The same, pushed 2, 4 or 8 texels away from the sun | 9.5%, 2.5%, 0.6%, and outdoors then up to 12% of the light is missing |
| No test of what a probe sees | 114% |
| The distance in the nearest direction | 33% |
| One or two planes instead of three | the worst point 560% and 480% |
| Four numbers instead of nine | outdoors +17%, 76% within |
| 6 × 6 directions instead of nine numbers | as good, 2.7 times the memory |
| 2 m instead of 1 m | outdoors 93%; a room turned by 20° has single points that leak fully |
| 256 directions instead of 64 | outdoors +1% more points, 4 times the memory and the rays |
| Other directions for each probe | noise instead of a small bias; outdoors 94.8% |
| Without the six numbers | the room with a window up to 65% too bright |

## Consequences

- **The room with a window stays off:** the sum by -7 to +5% from 9 to 15 h and by +41% at 17:30, with 52 to 87% of the points within 25%.
  A probe a metre from a wall is nearer to the sunny patch than the wall is, and one of 64 rays covers 0.8 m² at 2 m. Four times the directions and
  eight times the probes give 74 to 93%. So no probes that fit hold the 95% of M20.6 and M20.7; @@WINDOW@@. M22's rays start at the surface itself and have neither fault.
- **Something that moves throws no shadow into the indirect light** before M22. With the shadow map a door would have.
- **The CPU has lasting work:** about 5 thread-seconds for each degree of the sun with a full pool, a quarter of a thread in a day of an hour.
  Where a game's day is shorter, the steps of the sun get longer: a sun that is 4° old changes the light outdoors by 0.4%.
- **The triangles of the loaded cells stay in memory** on the CPU as a tree for these rays.
- Beyond 128 m a room is as bright as today: probes 4 m apart find no wall.
- At the edge of the closer probes the light jumps by up to 17% over 10 cm. M20.6 mixes both over a metre.
- From nothing, outdoors stands after 3 rounds, the room with a window after 12 to 18, a round being 16 frames.

## Alternatives considered

- **Baked for hours of the day:** the package, and no answer to weather, to `changed` or to a tree that falls.
- **Traced anew in each frame:** on a card without ray tracing it takes its rays from a tree in a compute shader; @@RAYS2@@. It is M22's way, for cards that have them.
- **No sun at a probe that sees no sky,** to make the shadow map usable: closed rooms are dark then, but rooms with an opening leak as before.
