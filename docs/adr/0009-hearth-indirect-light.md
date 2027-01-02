# ADR 0009 — Hearth: where a probe's light comes from

**Status:** accepted (M20.2, 2027-01-01). The code of the spike is thrown away; it stays on the branch `m20-2-measure`, commit `e1dad0b5`.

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
3. **What arrives is kept as nine numbers for each colour** (spherical harmonics), in 16 bits under one power of two, and six small ones: how much less of it arrives half a metre
   farther back, along each axis. 64 bytes in all.
4. **A place takes the eight probes around it, 3 cm off its surface, and leaves out those that do not see it:** if it lies more than 10 cm behind the
   plane of one of the three things that the probe met in the directions nearest to it. 50 cm for probes that are 4 m apart. Without any probe left there is no indirect light.
   The same rule holds for captured places; there it is worked out on the CPU, 8 bits for each, and again when probes around it come or go. (Since M20.5 a ray to each of the eight says it there, so no bounce goes through the wall of a turned room.)
5. **Probes are 1 m apart around what is built** and nearer than 32 m to the camera, in whole cells: from the ground to a metre above its top and a metre around it, with a ring of 2 m probes outside.
   2 m apart up to two cells away, and 4 m elsewhere, in cubes two high over the ground: three layers, the lowest of which is mostly under it. "Built" is an entity of M20.1's list that stands more than a metre above the ground in that column. Nothing stands in a solid or within 2 cm of a surface.
6. **A table of blocks of 4 m finds them:** the number of the first probe, one bit for each of 64 places, and one for each cell that is filled.

## Numbers

| | Captured and relit | Baked for hours | Traced anew in each frame |
|---|---|---|---|
| Closed rooms, mean and worst point (at most 2% and 5%) | **0.000%, 0.00%** | the same | not worked out |
| Outdoors, sum (at most 10%) | **-1.2 to +1.5%** | and -8.5% at 7:30 from mixing keys 2 h apart, -23% at 3 h | 0 in the mean, with noise |
| Outdoors, points within 25% (at least 95%) | **95.5 to 97.6%** | 98% of those, 49% at 3 h | by the number of rays |
| Time on the RTX 5080 (at most 1.5 ms, 1.65 with the sky) | **0.68 at p50, 0.72 at p99** in the village with the sky of M20.4 (0.26) in it, 0.44 in the closed room. The pool was full to 90%; a full one comes to 0.71 and 0.76, worked out | sampling only, 0.35 with the sky | 1 to 2.5 for the same light: a million rays in a frame, and one to the sun from most of what they meet, at 1 billion a second |
| Memory on the GPU (at most 226 MB) | 164 MB for 262,144 probes, worked out from the 147 MB that the village's 235,597 took | less: 54 bytes for each key | 20 MB and the triangles |
| Bytes in the package | 0 | 12.6 million open-ground probes of the 8 km world × 54 bytes × 7 keys = 4.8 GB | 0 |
| A cell of the village, one thread of the build server | **15 s** with probes 1 m apart, 2.9 s with 2 m, 0.6 s with 4 m: see below | none at run time | none |
| The sun, weather, and a changed wall | every one | the stored sky only | every one |

The first column is measured where nothing else is said; the other two are worked out, but for the error of mixing hours, which is measured. A billion rays each second without ray tracing hardware is what the
authors of fast tracers expect of a good card ([tinybvh](https://github.com/jbikker/tinybvh)), and not a number of ours.

The time by parts, on the RTX 5080 at 1080p, two runs with and two without, which differed by 0.003 ms:

| GPU ms, p50 / p99 | Village | Closed room |
|---|---|---|
| Relighting a sixteenth of the probes | 0.336 / 0.337 | 0.069 / 0.069 |
| Reading them in the lighting pass | 0.085 / 0.119 | 0.107 / 0.109 |
| The sky's light (M20.3 and M20.4) | 0.264 / 0.27 | 0.265 / 0.27 |

A quarter of the probes in each frame takes 1.18 ms, and all of them 4.57.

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
| 2 m instead of 1 m, as it is beyond 32 m | outdoors 93.5 to 95.7%; closed rooms 0.00%, also with the edge between both in the room; turned by 20° a room has single points that leak fully |
| 256 directions instead of 64 | outdoors +1% more points, 4 times the memory and the rays |
| Other directions for each probe | noise instead of a small bias; outdoors 94.8% |
| Without the six numbers | the room with a window up to 65% too bright |

## Consequences

- **The room with a window stays off:** the sum by -7 to +5% from 9 to 15 h and by +41% at 17:30, with 52 to 87% of the points within 25%.
  A probe a metre from a wall is nearer to the sunny patch than the wall is, and one of 64 rays covers 0.8 m² at 2 m. Under the sky alone it is 21 to 30% too bright, with 61 to 63% within; with probes 2 m apart 65% too dark. Four times the directions and
  eight times the probes give 74 to 93%. So no probes that fit hold the 95% of M20.6 and M20.7. What holds there instead the owner has said on 2027-01-02: `ROADMAP.md` ▸ M20. M22's rays start at the surface itself and have neither fault.
- **Something that moves throws no shadow into the indirect light** before M22. With the shadow map a door would have.
- **The capture is the narrow place, not the GPU.** The plan had 1 s for a cell of the village near the camera. The trial needs 15 s: 27,278 probes, 2.1 s for what they see and 11.5 s for the sun at
  eight places for each direction. It was built to be right and not fast, with a tree of `f64` that takes one ray at a time, 0.9 million in a second. At 20 m/s across the cells' corners three such cells come each 4.5 s, nine with probes 2 m apart and thirteen with 4 m.
  So M20.5 builds a tree for speed, keeps what the wider probes have captured already, and a cell shows with the sun at one place for each direction. That is as good outdoors; the other seven are for a small patch of sun in a room, and come when a thread is free. If that is not enough, the density falls.
  M20.5 did so: 1.3 s for such a cell and 0.25 s with probes 2 m apart, with all that it needs to show, and 1.7 s and 0.3 s more for the sun at all places. The density stays.
- **The CPU has lasting work:** about 5 thread-seconds each time the sun has moved a step, with a full pool and the trial's tree (worked out from 1 million rays in a second). With steps of 1° that is half a thread while the sun is up, in a day of an hour.
  Where a game's day is shorter, the steps get longer: a sun that is 4° old changes the light outdoors by 0.4% in the mean, but by 53% at the worst point, where a shadow's edge has moved on.
  With the tree of M20.5 it is about 1.2 s for the village and 1.5 s for a full pool, with one ray each (worked out from a cell's 0.13 s).
- **The triangles of the loaded cells stay in memory** on the CPU as a tree for these rays. What a cell's probes see depends on all that is up to three cells away, so that has to be there first, and the same each time.
- Beyond 128 m a room is as bright as today: probes 4 m apart find no wall.
- **What a frame lights is written beside the pool first,** 1 MB for a sixteenth of it, and copied in after. Otherwise a probe reads some of its neighbours before and some after their turn, and no two runs are the same. The trial did without.
- At the edge of the closer probes the light jumps by up to 17% over 10 cm. M20.6 mixes both over two metres. One metre was not enough: the wider probes stand higher and see up to 20% more.
- **The 64 directions stand in rings of four since M20.6,** each ring turned on by the golden part of a quarter, and no longer on one spiral. They are as even (no direction is more than 21° from one), and the same from the four sides that most walls have.
  Under the sky alone the room with a window is now 12 to 19% too bright with 57 to 62% of its points within 25%; on the spiral it was 33 to 42% and 37 to 44%.
- **What a probe sees ends 2 cm behind the plane that it met since M20.6,** and no longer 10: walls under 7 cm let light in.
- **The ring of 2 m probes is two columns wide since M20.6,** and a cube higher. With one, a wall could stand at its edge, and light came in. The village has 233,780 probes with it.
- From nothing, outdoors stands after 3 rounds, the room with a window after 12 to 18, a round being 16 frames. That is 3 to 5 s for a room, so what has just come or changed is lit in every frame until it stands.

## Alternatives considered

- **Baked for hours of the day:** the package, and no answer to weather, to `changed` or to a tree that falls.
- **Traced anew in each frame:** on a card without ray tracing it takes its rays from a tree in a compute shader, with the triangles of all loaded cells on the GPU, and light that has noise or comes late. It is M22's way, for cards that have them.
- **No sun at a probe that sees no sky,** to make the shadow map usable: closed rooms are dark then, but rooms with an opening leak as before.
