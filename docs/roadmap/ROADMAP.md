# Roadmap

Where the engine is, where it is going, and the milestones that get it there.
This is the only planning file: there is no document per task. An agent's
implementation plan goes in its PR description. Finished work, with its
decisions and deferred ledgers, is in [COMPLETED.md](COMPLETED.md).

Milestones continue the M0–M10 series. Tasks are numbered inside their
milestone (M11.1). The old task numbers 42–60 are mapped to their new home
under [Old task numbers](#old-task-numbers).

---

## Goal

One engine, one world technology, two kinds of game:

- **An MMO with a large seamless world**, in the style of World of Warcraft:
  200 or more players visible in one area, thousands per world through one
  database per zone.
- **Large offline open-world games**, in the style of The Witcher 3 or
  Cyberpunk 2077, on the same world and rendering technology.

The design limit for one world is 16×16 km. The weakest supported hardware
(the **floor**) is a GTX 1060 6 GB at 1080p and 30 fps on the low preset with
upscaling.

The libraries stay: Vulkano 0.35, `hecs` behind the engine's ECS API, Rapier,
SpacetimeDB and the in-house `crusty-gui`. The 2026-11 audit found no reason
to replace any of them (see [Settled decisions](#settled-decisions)).

## Where we are (2026-11)

A working editor, runtime and multiplayer stack. Details by subsystem are in
`docs/ARCHITECTURE.md`.

- **Rendering:** deferred PBR on Vulkano (G-buffer, one directional light
  with PCF shadows, SSAO, bloom, tonemapping), a render graph with
  graph-owned passes, a separate render thread fed by an owned `FramePacket`,
  shader hot reload, GPU compute particles, GPU skinning with instanced
  skinned draws.
- **ECS:** a wrapper over `hecs` with per-system access declarations and a
  validated sequential scheduler; `EntityGuid` identity; a plugin system.
- **World:** RON scenes and basic prefabs, cooked collision chunks, a
  deterministic greybox generator, `WorldStreamer` on a 64 m cell grid.
- **Animation:** `.animgraph` assets with state machines, blend spaces, a
  pipeline root with per-bone layering, IK and foot placement.
- **Graphs:** engine-independent graph crates checked for wasm32, script
  graphs that run through `GraphRunner`, a graph editor with debugging.
- **Editor:** `crusty-gui` with docking and per-document layouts, hierarchy,
  inspector, asset browser, viewport gizmos, play mode, undo for hierarchy
  and gizmo operations, theme tokens with a design lint.
- **Multiplayer:** a SpacetimeDB module with server-authoritative movement
  shared through `game_shared`, client prediction, a combat slice, interest
  management, the `tools/net_bots` load harness, packaged co-op verified.

What the audit found between this state and the goal:

| Area | Limit today |
|---|---|
| Verification | The engine has no frame capture and cannot start without a window, so an agent on a machine with no GPU cannot check rendering or the editor. Only `crusty-gui` has golden-image tests. |
| CI | `main` is red: three clippy sites on Linux and one failing editor test on Windows. No check is required. Linux never builds the editor. |
| Device | No minimum Vulkan version is checked and no device feature is enabled; the only extension is `khr_swapchain`. |
| Renderer | One vertex and index buffer per mesh, one descriptor set of four samplers per material, a CPU draw loop, one light, no velocity target. The G-buffer stores absolute world position in 16-bit floats, which loses 0.25 m of precision 256–512 m from the origin. |
| Server | About 150 active movers per module. `move_tick` scans every player row ever created, every input is its own transaction rewriting the public player row, the module is built for size, and the whole world's collision is compiled into it. |
| World | No level of detail, no terrain, full detail only within two cells (about 160 m). |
| Editor | No component schema: the Inspector is hand-coded and its edits bypass undo. No data assets, data tables or terrain tools. Prefab instances keep no link to their source. |
| Build size | `target/` reaches 60 GB because the dev profile keeps full debug info for every dependency at `opt-level = 3`. The SpacetimeDB SDK is 234 of the standalone client's 399 crates. |

## Status board

An agent claims a milestone by opening a draft PR titled with the milestone
id (`M13: …`) before it starts; open PRs are the lock, so check them first.
The **Claimed** column records that PR's link once it merges. Each PR updates
only its own milestone's row and section.

| ID | Milestone | Track | Depends on | Status | Claimed |
|---|---|---|---|---|---|
| M11 | Green `main` and the verification harness | Infra | none | ✅ (the GPU job waits for a runner, see [Owner actions](#owner-actions)) | [#17](https://github.com/nstoilov99/crusty-engine/pull/17) (M11.1), [#19](https://github.com/nstoilov99/crusty-engine/pull/19) (M11.2), [#22](https://github.com/nstoilov99/crusty-engine/pull/22) (M11.3), [#24](https://github.com/nstoilov99/crusty-engine/pull/24) and [#25](https://github.com/nstoilov99/crusty-engine/pull/25) (M11.4), [#26](https://github.com/nstoilov99/crusty-engine/pull/26) and [#27](https://github.com/nstoilov99/crusty-engine/pull/27) (M11.5), [#29](https://github.com/nstoilov99/crusty-engine/pull/29) and [#30](https://github.com/nstoilov99/crusty-engine/pull/30) (M11.6) |
| M12 | Build diet, upgrades and shared-API changes | Infra | M11 | ✅ | [#31](https://github.com/nstoilov99/crusty-engine/pull/31) (M12.1), [#32](https://github.com/nstoilov99/crusty-engine/pull/32) (M12.2), [#33](https://github.com/nstoilov99/crusty-engine/pull/33) (M12.3), [#34](https://github.com/nstoilov99/crusty-engine/pull/34) (M12.4), [#35](https://github.com/nstoilov99/crusty-engine/pull/35) (M12.5), [#36](https://github.com/nstoilov99/crusty-engine/pull/36) and [#37](https://github.com/nstoilov99/crusty-engine/pull/37) (M12.6) |
| M13 | Server scale I, ending in the 250-player go/no-go | Server | M12 | 🚧 M13.2 done | [#40](https://github.com/nstoilov99/crusty-engine/pull/40) (M13.1) |
| M14 | Renderer foundation and GPU-driven rendering | Render/World | M12 | 📋 specified | |
| M15 | Clustered lights, cascaded shadows, sky and fog | Render/World | M14 | 📋 outline | |
| M16 | World: camera-relative rendering, level of detail, terrain, cooking, anti-aliasing and upscaling | Render/World | M15 | 📋 outline | |
| M17 | Server scale II: zone databases, handoff, the MMO slice | Server | M13 | 📋 outline | |
| M18 | Editor data model | Editor/Data | M12 | 📋 outline | |
| M19 | Offline slice: saves, navigation, game UI, gameplay nodes | Editor/Data | M16, M18 | 📋 outline | |
| M20 | Global illumination | Render/World | M16 | 📋 outline | |

Awaiting the owner: the Task 41.7 live check (demo parity at `aim = 0`,
upper-body hold at `aim = 1`, `--stress-anim 300` within 5% of Task 41.5),
and the [owner actions](#owner-actions) below.

---

## How work runs

### Tracks

Four tracks. Infra runs alone; afterwards the other three run in parallel,
one agent each. A track owns its paths: other tracks do not edit them except
through a hot-path PR.

| Track | Milestones | Owns |
|---|---|---|
| **Infra** (runs alone) | M11, M12 | `.github/`, `scripts/`, `tools/xtask`, root `Cargo.toml` and `Cargo.lock`, the verification harness |
| **Server** | M13 → M17 | `server/`, `game_shared`, `game_client_net`, `tools/net_bots` |
| **Render/World** | M14 → M15 → M16 → M20 | `engine/src/engine/{core,rendering,adapters,camera,world}`, shaders, the terrain runtime |
| **Editor/Data** | M18 → M19 | `engine/src/engine/editor`, `crates/crusty-gui`, the graph crates, scenes, prefabs, assets |
| **World tooling** (optional fifth agent) | world-tooling tasks of M16, the follow-up ledger | `tools/greybox_gen`, `tools/collision_cooker`, the terrain bake tool, asset cooking |

The world-tooling role shares no files with the renderer; without a fifth
agent, Render/World takes those paths.

**What may run at the same time:**

1. M11, then M12. Nothing runs beside them, because they change CI, the
   manifests and APIs every crate uses.
2. After M12: M13, M14 and M18 together.
3. Then M17, M15 → M16, and M18 → M19 together.
4. M20 last.

Waits across tracks: M19 needs M16 and M18. Terrain brushes in M18 need the
terrain runtime from M16. With one agent, follow the numbers.

**Shared tools.** Infra owns the `tools/xtask` framework. A subcommand
(`server-gate`, `bench`) lives in its own module and belongs to the track
that adds it. Visual scenarios are one file per track under
`tests/visual/`, so tracks do not edit each other's lists.

**Hot paths.** These change only in a small standalone PR that merges before
the work depending on it, and the agent names it when it claims the
milestone: `Cargo.lock`, the ECS API (`engine/src/engine/ecs`), `FramePacket`,
and the paths no track owns (`game_client/`,
`engine/src/engine/{gui,animation,physics,plugins,scripting}`). Paths a track
owns (`game_shared`, for example) are reached the same way by other tracks,
reviewed by the owning track.

### How much detail each milestone has

M11 to M14 are fully specified below: every task has a goal, scope,
what is out of scope, dependencies, acceptance and how to verify it.

M15 to M20 are outlines: goal, demo, dependencies and the numeric gate. The
scope is left open; the gate is not. The agent that starts one of them first
expands it in this file to the level of M11–M14, as a docs-only PR that gets
a council review (`council` skill) and merges before that milestone's first
code PR. An expansion may tighten a gate. Loosening or replacing a gate needs
the owner's approval, recorded in that PR.

### Verification

Agents build on Ubuntu with no GPU. Everything below must also run on
Windows.

- **The harness (M11)** is how an agent checks its own work: a surfaceless
  offscreen mode for the client and the editor, fixed time step and seed,
  frame capture to PNG, golden-image comparison, input replay, and UI
  automation that finds widgets by stable id. Image goldens are compared on
  Linux with Mesa's CPU Vulkan driver (lavapipe), which is the reference
  platform. The agent machine and CI use the same pinned Mesa version.
- **New automation is one Rust program**, `cargo xtask <command>` in
  `tools/xtask`, so there is a single implementation for both systems. The
  existing paired `.sh` / `.ps1` scripts stay.
- **Every PR states what was verified live, what is proven by tests, and
  what was not run.**

Performance is accepted in three tiers, on fixed scenes and camera paths:

| Tier | Where | What it checks | Gate? |
|---|---|---|---|
| 1 | CPU Vulkan, every PR | Counters: draw and indirect calls, triangles submitted and after culling, culled fraction, lights per cluster, GPU memory (at most 3 GB at the floor preset). CPU frame and record time are reported. | Counters are hard gates; times are not |
| 2 | The RTX 5080 runner, fixed settings and driver | GPU time per pass, CPU frame time and record time against a committed baseline | Fails at +5% p50 or +10% p99 |
| 3 | The RTX 5080 runner | The floor preset at 1080p against one eighth of the floor frame budget (4.2 ms) | Recorded only |

Frame rate on floor hardware is certified only on a floor-class card. A new
pass has no baseline to regress against, so the milestone that adds it states
an absolute tier 2 budget for it.

The **floor preset** is a named settings file created in M11.6 (today's
defaults at 1080p); later milestones extend it. GPU memory is the sum of the
engine's own allocations, so it does not depend on the driver. The tier 1
gates apply from the task that adds each counter.

### Merge policy and PR evidence

`CLAUDE.md` carries the line `Merge policy: owner` or `Merge policy: agents`.

- `owner` is the default, and a missing or unreadable line means `owner`:
  agents open PRs and the owner merges them.
- `agents` lets an agent merge its own PR once the evidence below is
  complete.
- Agents never edit that line. A PR that touches it is merged by the owner
  only.
- "Full send" in a request authorises merging that one PR.
- For the PR skills (`babysit-pr`, `full-send`), `Merge policy: agents`
  counts as the user's explicit request to merge.
- Nobody merges on red, and nobody uses `--admin` to get past a check.

Evidence a PR carries before anyone merges it:

1. Required checks green on the head commit, and the branch up to date with
   `main`.
2. The plan and the acceptance checklist in the description, with proof for
   each item.
3. Harness output, once the relevant harness exists and exercises the
   change: counters JSON, screenshots for visual changes, the bot table for
   server changes, the RTX 5080 result for performance changes.
4. A table separating verified live, proven by tests, and not run.
5. An independent review, with each finding fixed or dismissed in writing.
6. No test deleted or loosened. Every new dependency justified in one line.
7. The roadmap status updated in the same PR.

### Closing a task

The task's own PR moves its section from this file to COMPLETED.md, with
the date, the decisions taken, the acceptance results and a deferred ledger,
so that nothing is left to do after the merge. The `roadmap-task` skill lists
every file a close-out touches.

### Owner actions

Only the owner can do these. Agents work around them until they are done.

| Action | Needed by |
|---|---|
| Make these four checks required on `main`, once #17 has merged: `Windows`, `Linux`, `wasm32 (game_shared, graph interpreter)`, `Design lint` | now |
| Install the Claude GitHub App (https://github.com/apps/claude), or leave the AI-review jobs skipping | any time |
| Decide whether the Windows desktop (RTX 5080) becomes a self-hosted runner; the repository is public, so read [gpu-runner-setup.md](../gpu-runner-setup.md) first. Until then `cargo xtask bench --check` is run there by hand | any time |
| Choose production server hosting | end of M17 |

If the owner registers the runner, `gpu.yml` measures each merge to `main`
and any PR commit that whoever holds merge authority labels `gpu-check` (see
its header). Until then nothing is measured by itself: a change that may cost
frame time needs `cargo xtask bench --check` run by hand on the desktop.

---

## M11: Green `main` and the verification harness

**Track:** Infra. **Goal:** an agent on a machine with no GPU can prove that
a rendering or editor change works, on a `main` branch whose checks mean
something.

**Demo:** `cargo xtask verify` on Ubuntu captures the locomotion demo and the
editor on lavapipe, compares them with committed goldens, replays a scripted
editor session that clicks widgets by id, and exits 0. The same command runs
on Windows, where it compares counters and no image (proven in M11.5).

**Done:** M11.1 Green `main` and required checks
([#17](https://github.com/nstoilov99/crusty-engine/pull/17)), M11.2
Surfaceless offscreen mode and frame capture
([#19](https://github.com/nstoilov99/crusty-engine/pull/19)), M11.3
Golden images and counter checks
([#22](https://github.com/nstoilov99/crusty-engine/pull/22)), M11.4
Input replay and UI automation
([#24](https://github.com/nstoilov99/crusty-engine/pull/24),
[#25](https://github.com/nstoilov99/crusty-engine/pull/25)), M11.5
Windowed smoke test and the agent entry point
([#26](https://github.com/nstoilov99/crusty-engine/pull/26),
[#27](https://github.com/nstoilov99/crusty-engine/pull/27)) and M11.6
GPU runner workflow and baselines
([#29](https://github.com/nstoilov99/crusty-engine/pull/29),
[#30](https://github.com/nstoilov99/crusty-engine/pull/30)); see
[COMPLETED.md](COMPLETED.md#m111-green-main-and-required-checks).

---

## M12: Build diet, upgrades and shared-API changes

**Track:** Infra. **Goal:** a smaller, current, cleaner base, with every
repository-wide mechanical change made while nothing else is in flight.

**Demo:** a before-and-after table of crate counts and `target/` size, the
harness still green, and the M8 load scenarios passing on SpacetimeDB 2.16.

**Done:** M12.1 Remove unused dependencies and put networking behind a
feature ([#31](https://github.com/nstoilov99/crusty-engine/pull/31)); M12.2 Dev
profile that does not fill the disk ([#32](https://github.com/nstoilov99/crusty-engine/pull/32)); M12.3 One math
library ([#33](https://github.com/nstoilov99/crusty-engine/pull/33)); M12.4 Vulkan
device features ([#34](https://github.com/nstoilov99/crusty-engine/pull/34)); M12.5
SpacetimeDB 2.6 to 2.16 ([#35](https://github.com/nstoilov99/crusty-engine/pull/35)); M12.6
Systems take `&World` ([#36](https://github.com/nstoilov99/crusty-engine/pull/36),
[#37](https://github.com/nstoilov99/crusty-engine/pull/37)). See
COMPLETED.md: [M12.1](COMPLETED.md#m121-remove-unused-dependencies-and-put-networking-behind-a-feature),
[M12.2](COMPLETED.md#m122-dev-profile-that-does-not-fill-the-disk),
[M12.3](COMPLETED.md#m123-one-math-library),
[M12.4](COMPLETED.md#m124-vulkan-device-features),
[M12.5](COMPLETED.md#m125-spacetimedb-26-to-216),
[M12.6](COMPLETED.md#m126-systems-take-world).

---

## M13: Server scale I

**Track:** Server. **Goal:** find out, with numbers, whether one SpacetimeDB
database can hold 250 players and show 200 of them to each other in one
place.

**Demo:** one command runs the gate and prints the table below with a pass
or fail on each line.

**What limits it now:** each input is its own reducer and rewrites the public
`player` row to bump `last_input_seq`, so every input fans out to every
subscriber. A crowd in one place gets more than the server can send, and it
runs out of memory (M13.3). The cost of the tick itself, the other half of
the 2026-11 audit, is gone since M13.2.

**Done:** M13.1 One command measures the gate
([close-out](COMPLETED.md#m131-one-command-measures-the-gate)); M13.2 Tick cost
([close-out](COMPLETED.md#m132-tick-cost), with the numbers to compare M13.3
with).

### M13.3 Replication writes

**Goal:** a player's input costs the server one small private write, and
each subscriber receives only what it can use.

**Scope:**
- Inputs stop rewriting the public `player` row. The input sequence
  acknowledgement moves to a row only its owner receives.
- Split the wide `player` row into a narrow, quantised position row that
  changes every tick and a row for everything that changes rarely.
- Clients may send two or three inputs in one call.
- The far tier updates at a reduced rate (5 to 10 Hz).
- Client prediction and reconciliation follow the new rows; the protocol
  version is bumped.

**Out of scope:** more than one database (M17).

**Depends on:** M13.2.

**Acceptance:**
- Two packaged clients play together as before: movement, combat, respawn.
- Prediction error in the bot report does not rise against M13.2.
- The PR shows the gate table before and after.

**Verify:** `cargo xtask server-gate`; the packaged smoke test; the two
client check is listed as verified live or not run.

### M13.4 The gate

**Goal:** a decision, written down.

**Setup:** the Ubuntu agent machine, server and bots on the same machine,
50 bots per process, production collision, inputs at 20 Hz, a fresh database
seeded with 2,000 offline rows. Three runs of 10 minutes each after a 60 s
warm-up. **Every bar must hold in all three runs:** no best-of and no
averaging across runs.

| Scenario | Simulation rate | `move_tick` p95 | Client round trip p50 / p95 |
|---|---|---|---|
| uniform-250 | at least 19.5 ticks/s in every minute | at most 35 ms (maximum 50 ms) | at most 40 / 80 ms |
| hotspot-250: all in one 3×3 near area, each client receiving at least min(N − 1, 200) other full-detail avatars, dispersing at the end | at least 19.5 ticks/s | at most 40 ms | at most 60 / 150 ms |

- Hotspot only: staleness of visible players p95 at most 250 ms, and back
  within the uniform bars 20 s after dispersing.
- Regression: churn-100 round trip p50 at most 43 ms; thrash-50 at most 3
  swaps per bot in 120 s.
- All scenarios: zero unexpected disconnects (scheduled churn cycles
  excluded) and at least 99% of pings returned.
- Soak: 30 minutes of uniform-250 with resident memory growing by at most
  10%.

**If uniform-250 fails:** no area cap can be set. Profile the run and take
the result to the owner before anything else.

**If only hotspot bars fail:** N is the largest hotspot count that passes
every hotspot bar while uniform-250 still passes. Profile the failing run.

- **N is 150 or more, and WASM stepping is not the dominant cost:** N
  becomes the cap per area. Crowds above it are split by layering, the far
  tier runs at a reduced rate, and M17 moves ahead of M15.
- **N is below 150, or WASM stepping is still dominant after M13.2:** spike
  a native Rust movement worker, with SpacetimeDB kept for persistence and
  subscriptions, and take the result to the owner before adopting it.

**Depends on:** M13.3.

**Acceptance:** the three-run tables, the soak result and the decision are in
the M13 close-out in COMPLETED.md.

**Verify:** `cargo xtask server-gate --runs 3 --soak`.

---

## M14: Renderer foundation and GPU-driven rendering

**Track:** Render/World. **Depends on:** M12.

**Goal:** the renderer draws a scene of any size in a fixed, small number of
draw calls, and nothing in it depends on distance from the world origin.

**What it replaces:** per-mesh buffers become shared geometry pools; the
four-sampler descriptor set per material becomes a bindless texture array
and a material buffer; the CPU draw loop becomes compute culling that feeds
indirect draws with a count; world position in the G-buffer is rebuilt from
depth. The velocity target, per-frame jitter and previous-frame matrices
that anti-aliasing needs land here as well. Kept as they are: the render
thread and `FramePacket` hand-off, graph-owned passes, `PassPipelineBuilder`
(which learns to take a given layout), and the instance and palette buffers
indexed by instance.

**Demo:** the harness captures a 10,000-object scene and the existing
goldens with the new path.

**Gate:**
- Tier 1, scene `bench_10k` (10,000 static instances, at least 50 meshes
  and 20 materials): at most 16 indirect draw calls for the opaque G-buffer
  pass; the GPU culling result equals a CPU reference cull for every
  captured frame, except objects whose bounds lie within 1 cm of a frustum
  plane; the visible geometry matches the pre-M14 renderer's; GPU memory at
  most 3 GB at the floor preset.
- `bench_100k` (100,000 instances) renders with the same draw-call bound.
- The reference scene moved 4 km from the origin matches its render at the
  origin within the golden tolerance (lighting, shadows and SSAO).
- Existing scenes match their pre-M14 goldens within tolerance; any re-bless
  is explained image by image.
- Tier 2: record time for `bench_10k` at most 25% of the pre-M14 renderer's
  on the same scene; G-buffer GPU time not above the pre-M14 renderer's. The
  main thread's time (`cpu_ms`) is not above it either, so that work cannot
  move there instead.

The gate is measured in M14.5 and once more at the end of M14.6.

**What the gate's words mean:**
- **Golden tolerance:** the one `crusty-gui` uses: at most 0.05% of the pixels
  differ by more than 2 of 255 in a channel. If a correct result does not hold
  it, the PR shows the measured difference and its cause, and the owner decides
  on another number for that one comparison, until M14 is closed. Goldens the
  gate does not name stay exact.
- **The pre-M14 renderer** is the last commit of M14.1, tagged `pre-m14`.
- **Pre-M14 goldens:** its images of the scenarios that existed before and run
  without the editor, and of the reference scene. They are in a folder that no
  task re-blesses; when Mesa changes, it is made again from the tag. Until M14
  is closed, `verify` compares with them too, also with `--bless`. The bench
  scenes are held to the old renderer by their counters, because their shadows
  change for the better in M14.2.
- **Reference scene:** `scenes/locomotion_demo.scene`, frame 0, with SSAO on. It
  has a sun with shadows and a skinned character.
- **4 km:** the offset nearest to 4,000 m on both horizontal axes that is a
  whole number of shadow texels along the light's axes. Shadow texels then fall
  on the scene as they do at the origin, and the check measures precision only.
- **Not above** (tier 2): `pre-m14` is built and measured twice in the same
  session as the new renderer; not above the slower of the two. All of M14's
  limits on times are for p50. The limits of `bench --check` hold beside them,
  against M14.1's baseline, which stays until M14 is closed.
- **Tier 2** runs on the owner's RTX 5080 by hand until the GPU runner is
  registered, as in M11.6.

**What was found in the code** and shapes the tasks (read 2026-12-26):
- The device features for all of this are required since M12.4.
- The G-buffer position is `RGBA16F` and absolute: steps of 2 to 4 m at 4 km.
  The shadow box is ±50 m around the world origin, not the camera.
- Depth is not reversed. A position rebuilt from it steps by 15 cm at 500 m.
- Vulkano locks a bound vertex or index buffer as a whole from submit until the
  frame is signalled finished, and refuses a write into any part of it. The
  render thread signals right after the flush, so after that vulkano reports
  no conflict although the GPU still reads.
- Headless runs wait for each frame. No golden can show a range that is reused
  too early.
- Packets can be dropped without being drawn (a minimised window, a new
  swapchain).
- Vulkano's checked draws need every allocated slot of a texture array
  written, and record every texture in the set again for each draw.
- The main thread keeps a second `DeferredRenderer` for descriptor layouts and
  the default material. Shader hot reload acts on that one, which draws nothing.

**Paths of others:** `FramePacket` and `game_client/` (every task),
`tools/xtask` (M14.1, and the smoke run of M14.3), `engine/src/engine/assets`
and the editor's previews (M14.3, M14.4) change in small PRs of their own that
merge first, as under [Tracks](#tracks). Scenarios go in
`tests/visual/render.ron`.

### M14.1 Scenes and numbers of the old renderer

**Goal:** the gate can be measured, and what it compares with exists before
anything is replaced.

**Scope:**
- `bench_10k` and `bench_100k`, generated from a seed like `--stress-anim`:
  static instances of 50 meshes and 20 materials with albedo textures, no two
  surfaces at the same depth, and few enough triangles for lavapipe. Each
  instance's mesh and material are chosen independently, so the old renderer
  needs about 1,000 batches. A fixed camera path sees between 10% and 60% of
  them. Both have shadows on and run the floor preset.
- Scenarios can name a preset, a limit for a counter, an offset that moves the
  scene and its camera, and another scenario's golden to compare with. A limit
  that is exceeded fails, also with `--bless`. Both bench scenes limit
  `gpu_memory_bytes` to 3 GB.
- New counters for each pass that draws meshes: direct draws, indirect draws,
  instances and triangles after culling. For the camera also a fingerprint of
  the visible instances and their meshes that does not depend on their order.
- `record_ms` covers all of the render thread's own work for a frame, without
  waits.
- The pre-M14 goldens, and in `benchmarks/` both bench scenes and the reference
  scene with SSAO on, with the old renderer's baseline from the RTX 5080.
- The windowed `--benchmark` goes, with its editor command. `cargo xtask bench`
  has replaced it, and its own renderer would have to follow every task here.

**Out of scope:** any change to how something is drawn.

**Depends on:** M12.

**Acceptance:**
- `cargo xtask verify` passes with the new scenarios, and existing images are
  unchanged.
- The close-out has the old renderer's numbers for the three scenes: draw
  calls, instances and triangles, memory, `cpu_ms`, record time and GPU time
  per pass, and the record time of a frame without instances. If 25% of the
  `bench_10k` record time is not clearly above that, the owner hears it now.
- The old renderer fails the 4 km comparison; the PR shows it. The scenario
  itself is added in M14.2.
- Test: a counter above its limit fails, with and without `--bless`.

**Verify:** `cargo xtask verify`; `cargo xtask bench` on the RTX 5080.

### M14.2 Position from depth

**Goal:** the picture does not depend on where in the world it is taken.

**Scope,** as two PRs:
- **Reversed depth** in every pass that tests, reads or linearises it: geometry,
  SSAO, particles, grid, debug lines, and the helpers that project a point. The
  shadow map, the editor's previews and thumbnails keep theirs.
- **Position from depth.** The position target goes. Lighting and SSAO rebuild
  the position relative to the camera, with matrices from a per-frame uniform
  buffer: one more does not fit in the guaranteed 128 bytes of push constants.
  Background pixels are found by their depth and get a rule of their own; today
  they read the world origin.
- The vertex shaders subtract the camera's position from the instance's and
  use a view matrix without translation, so no large numbers meet. Simulation,
  instance data and CPU culling stay absolute.
- The shadow box follows the camera in whole texels of a grid that is anchored
  at the world origin.

**Out of scope:** cascades (M15); grid, particles and debug lines far from the
origin, and the 16 km gate (M16).

**Depends on:** M14.1.

**Risk:** the old renderer's position is off by up to 4 mm in the reference
scene, which moves its soft shadow edges. The right image may therefore leave
the tolerance of its pre-M14 golden. That is the owner's decision described
above, not something to imitate. So is a single pass that gets slower while the
sum below falls.

**Acceptance:**
- A permanent scenario: the reference scene at 4 km against the golden of the
  one at the origin.
- That comparison can fail: the scene at the origin without SSAO, and the one
  without shadows, do not pass it (test).
- Test: planes at about 500 m, rebuilt from the depth target at the centre of a
  pixel, are within 1 cm of where they are.
- One particle in front of a box, one behind it, and a debug line on a floor are
  drawn right (capture).
- Each existing image that changes is explained, with the measured difference.
- The G-buffer is 8 bytes per pixel smaller.
- Tier 2, reference scene with SSAO and `bench_10k`: the sum of geometry,
  lighting, SSAO and its blur is not above M14.1's.

**Verify:** `cargo xtask verify`; `cargo xtask smoke`; `cargo xtask bench`.

### M14.3 Shared geometry

**Goal:** all meshes live in a few large buffers, so one draw can reach many
of them.

**Scope:**
- Blocks of a fixed size, each a vertex and an index buffer. A full pool gets
  another block; nothing is copied when it grows. A mesh larger than a block
  gets one of its own.
- Blocks live in device memory only: a card like the GTX 1060 shows the CPU just
  256 MB of its memory. Meshes are filled through a staging buffer, by a copy
  that the render thread records at the start of a frame's command buffer.
  Uploads of a dropped packet wait for the next frame that is drawn. A preview,
  docked or in a window of its own, draws a mesh only when the frame that
  uploaded it is done on the GPU.
- **When a range may be reused:** when no queued packet, no preview and no frame
  on the GPU can still read it. A dropped packet counts as done. There is no
  time-out that reuses early.
- Geometry, shadow and preview passes draw from the blocks, in the batches they
  have today. `GpuMesh` holds ranges and bounds.

**Out of scope:** a smaller vertex for static meshes and compressed vertices
(M16, with cooked meshes); moving ranges to close gaps.

**Depends on:** M14.1.

**Acceptance:**
- Images are unchanged, byte for byte.
- Allocator tests: no reuse while a queued packet, a preview or an unfinished
  frame holds the range; a dropped packet frees it; no overlap in a long random
  run; an emptied block is given back.
- A headless test loads, draws and unloads the greybox world twice; each time
  the pools end with the bytes they started with.
- A smoke run with the validation layer that streams greybox cells in and out:
  no message and no refused upload. It does not prove the reuse rule; the tests
  do.

**Verify:** `cargo xtask verify`; `cargo xtask smoke`; `cargo test -p
rust_engine`.

### M14.4 Bindless materials

**Goal:** changing the material is an index, not a descriptor set.

**Scope:**
- One set for all materials: an array of textures, a shared sampler, and a
  buffer of material parameters. An instance carries its material's index, and
  batches no longer split by material: one draw for each mesh.
- The set is never changed. It has as many slots as there are textures in use,
  all written, and a new or reloaded texture or material makes a new set. A
  packet's indices belong to the set it carries. Frames in flight keep the old
  one, so nothing needs a rule for reuse and the checked draws work.
- One layout with a variable count. Its upper bound is the engine's limit on
  textures: it is checked against the device, and more textures than that are an
  error with a message. The sets need an allocator of their own, because vulkano
  sizes a pool for 32 sets of the upper bound.
- Making the set and recording a frame are measured with 1,000 textures before
  the rest is built. Only if that is too slow is another way chosen.
- `PassPipelineBuilder` accepts a given descriptor layout; reflection cannot
  describe the array. A reloaded shader uses the same one.
- A reloaded texture and a changed `.matinst` reach the screen.
- The main thread's `DeferredRenderer` goes, and shader hot reload acts on the
  render thread's.

**Out of scope:** compressed textures and mips (M16), a material editor, alpha
test and transparency, debug views.

**Depends on:** M14.3.

**Acceptance:**
- Images are unchanged, byte for byte. A difference is allowed only where two
  surfaces have the same depth, and is shown.
- `bench_10k` binds one material set in the geometry pass (counter).
- Tests: a texture replaced while a frame that shows it is queued; a missing
  texture, which shows the fallback.
- Editor: a changed shader, a reloaded texture and a changed `.matinst` appear
  in the viewport. Verified live, with captures in the PR.
- Editor GPU memory falls by the second renderer's targets.
- Tier 2: record time of `bench_10k` not above M14.1's.

**Verify:** `cargo xtask verify`; `cargo xtask smoke`; `cargo xtask bench`.

### M14.5 GPU culling and indirect draws

**Goal:** the number of draw calls does not depend on the scene.

**Scope:**
- `FramePacket` carries every instance, neither culled nor sorted, written in
  one go: matrix, bounds, mesh, material, palette. The buffer keeps its ring.
- A compute pass culls them for a list of views, here the camera and the shadow
  box, and writes indirect commands with a count for each view. It is recorded
  before the render graph, like the particles' compute.
- Geometry and shadow pass draw with `draw_indexed_indirect_count`, one call for
  each block. The direct draws go.
- The same instances give the same commands in the same order in every run, or
  exact goldens become flaky where two surfaces have the same depth.
- That call is `unsafe` in vulkano: its limits are ours to keep. The buffer of
  indirect commands has room for every instance, and each frame in flight has
  its own.
- The instance ring no longer goes on after waiting for 2 s: it waits, or the
  frame fails.
- The CPU test of today stays as the reference for the camera, and the same test
  against the shadow box is added for the shadow view, where skinned casters
  always count. `verify` turns both on and reads back the buffers the draws
  used; `bench` does neither. In `verify` the counters of instances and
  triangles come from the reference, so that they are equal on every system;
  `bench` reports only what is counted where it is recorded, such as draw calls.

**Out of scope:** instances kept on the GPU between frames (M16, when foliage
makes their number large); occlusion culling; level of detail (M16); a cull per
cascade (M15); bounds that follow an animation: skinned meshes keep those of
the bind pose for the camera and are always drawn into the shadow map.

**Depends on:** M14.2, M14.4.

**Acceptance:**
- `bench_10k` and `bench_100k`: between 1 and 16 indirect calls in the geometry
  pass and in the shadow pass, and no direct draw in either.
- For each view and captured frame, the instances in the GPU's commands are
  those of the reference, each once and with the right mesh. At most 0.1% of
  them may differ, and only where the test decides by less than 1 cm; the number
  is printed.
- `bench_10k`: instances, triangles and the fingerprint of the camera's view
  equal M14.1's.
- Images are those of M14.4, byte for byte. A difference is allowed only where
  two surfaces have the same depth, and is shown.
- Tests: a view that sees nothing, one that sees everything, a caster behind the
  camera whose shadow is in the picture, and equal commands in repeated runs.
- Tier 2 on `bench_10k`: record time at most 25% of M14.1's; `cpu_ms`, geometry
  GPU time and whole GPU time not above; the cull pass at most 0.1 ms.

**Verify:** `cargo xtask verify`; `cargo xtask smoke`; `cargo xtask bench`.

### M14.6 Velocity and jitter

**Goal:** the frame has what temporal anti-aliasing needs, and nothing
visible changes.

**Scope:**
- A velocity target: how far each pixel moved on screen since the last frame, in
  render pixels. An instance also carries its last matrix, and a skinned one
  its place in the last palette.
- The palette ring keeps a region until the last frame that reads it is done,
  that is one frame longer, also when it grows. It needs a region more for that:
  with today's four, the main thread would wait for a frame that waits for it.
- A jitter offset in the projection, off by default. What is rebuilt from depth
  uses it; velocity does not contain it.
- **No history:** the first frame, a camera cut, a resize, another scene or
  world, a packet that was dropped before this one, and a new instance. Velocity
  is then zero, and the frame or instance says so.

**Out of scope:** the anti-aliasing itself, particles in the velocity target,
and grid and debug lines over a jittered picture (M16).

**Depends on:** M14.2, M14.5.

**Acceptance:**
- With jitter off, images are unchanged, byte for byte.
- With tone mapping as the only effect, a jitter of exactly one pixel gives the
  same image shifted by one pixel, within the golden tolerance and without the
  border, and the velocity of a still scene stays zero.
- Test: the velocity target is read back at points on a moving box, a character
  that stands still and moves an arm, and a still box under a moving camera.
  Each moves by at least 8 pixels, and the target agrees within half a pixel
  with the points projected on the CPU.
- Tests: velocity is zero after each case of "no history", and a palette region
  is not rewritten while a frame reads it as its last one.
- The whole gate of M14 is measured once more, with M14.5's limits on the cull
  pass and the whole GPU time, and the results are in the close-out.

**Verify:** `cargo xtask verify`; `cargo xtask smoke`; `cargo xtask bench`.

## M15: Clustered lights, cascaded shadows, sky and fog

**Track:** Render/World. **Depends on:** M14. Carries old Tasks 47 and 48
and the light-culling half of 49.

**Goal:** many lights, sun shadows that hold over a long view distance, and
an outdoor scene that looks like one.

**Scope notes:** point and spot lights culled into clusters; four shadow
cascades with casters culled per cascade on the GPU and texel snapping (the
camera orbits); a procedural sky with time of day driving the sun; distance
and height fog in the lighting pass. Animation throttling ignores the shadow
frustum today; revisit it once cascades exist.

**Demo:** a captured day-to-dusk sweep over the greybox world, and a night
scene with 1,024 lights.

**Gate:**
- Tier 1, scene `bench_lights` (1,024 point and spot lights): the clustered
  render matches a brute-force reference that evaluates every light per
  pixel, within the golden tolerance; at most 64 lights in any cluster.
- Shadow passes use at most 4 × the opaque pass's indirect draw calls.
- Shadow stability: each cascade's origin snaps to whole texels, and the
  shadow term sampled at fixed world points does not change when the camera
  moves by less than one shadow texel.
- Tier 2 absolute budgets at 1080p on the RTX 5080: lighting with 1,024
  lights at most 1.5 ms; four cascades on `bench_10k` at most 1.5 ms; sky
  and fog at most 0.5 ms.

## M16: World

**Track:** Render/World, with world tooling for the optional fifth agent.
**Depends on:** M15. Carries old Tasks 44 and 46.

**Goal:** an 8×8 km world that streams, holds its detail budget at any view
distance, and has terrain; then the image is stabilised and upscaled.

**Scope notes:**
- Camera-relative rendering, so precision does not depend on position: grid,
  particles and debug lines (meshes and lighting have it since M14.2).
  Simulation stays in `f32`: at 8 km the step is about 1 mm.
- A baked level-of-detail chain per cell mesh and one merged proxy per 4×4
  cells for the far field.
- Terrain authored on a heightfield and baked to streamed cell meshes on the
  existing cell grid, collided as a heightfield on client and server. Mesh
  patches for overhangs and caves come later. Unreal 5.8's Mesh Terrain is
  experimental and is not the model for the first version.
- Cell and asset cooking: compressed textures, cooked meshes, precompiled
  shaders, dependency tracking with incremental re-cook, and paks that are
  read by range instead of loaded whole. `tools/collision_cooker` and
  `WorldStreamer` are the precedents to generalise.
- Instanced foliage and props through the GPU-driven path, with instances that stay
  on the GPU between frames (left to this milestone by M14.5).
- Closing tasks, after everything above: temporal anti-aliasing, then
  temporal upsampling in the same resolve (50–100% render scale). Vendor
  upscalers are out of scope.

**Demo:** a scripted fly-through of a generated 8×8 km world, captured by
the harness.

**Gate:**
- Fly-through on the fixed path, in the harness: process memory at most
  6 GB; GPU memory at most 3 GB at the floor preset; at most 64 indirect
  draw calls and 3 million triangles submitted per frame at the floor
  preset.
- The same fly-through in real time at 60 m/s on the RTX 5080 runner: no
  frame is missing a cell inside the near radius. (A fixed-step run on
  lavapipe would pass this trivially.)
- Precision: a close-up of fine geometry placed 16 km from the origin on
  both axes, the far corner of the design limit, matches the same shot at
  the origin within the golden tolerance.
- Terrain collision passes the client and server parity suite.
- Touching one texture re-cooks only what depends on it; the world streams
  from a pak with no pak fully in memory.
- Anti-aliasing: with a static camera, the converged image has a structural
  similarity of at least 0.95 with a 16× supersampled reference. One second
  after a moving object has passed, the pixels it covered are within the
  golden tolerance of the static background.
- Upsampling at 67% render scale: structural similarity of at least 0.92
  against native-resolution output on the static goldens.
- Tier 2: the fly-through's frame time baseline is committed, with absolute
  budgets for the new passes stated in the expansion.

## M17: Server scale II

**Track:** Server. **Depends on:** M13. If the M13 gate caps an area below
250, this moves ahead of M15.

**Goal:** thousands of players in one world, across databases, without the
player noticing a border.

**Scope notes:** one database per zone, each loading only its own zone's
collision from a table instead of compiling the whole world into the module;
handoff between zones through SpacetimeDB's asynchronous inter-database
calls (outbox tables); clients subscribed to both databases near a seam.
Publishing gameplay data tables to zones is M18's publisher and is not part
of this milestone. Hosting is chosen by the owner at the end.

**Demo (the MMO slice):** a packaged client walks across a zone border in
the middle of a fight, among bots, and nothing is lost.

**Gate, on the agent machine:**
- Four zone databases and 500 bots, with one zone held at the per-area
  population M13 supports and the rest spread over the others. Each bot
  crosses a seam at least 10 times in 10 minutes.
- Every handoff carries a transfer id and ends as exactly one of committed
  or rolled back. No identity is active in two zones for longer than 1 s,
  none stays in transit longer than 5 s, and at the end every identity is
  active in exactly one zone. (Zones commit independently, so a simultaneous
  one-row audit across them would be unsound.)
- Handoff takes at most 500 ms at p95, and the client's position error at
  handoff is at most 0.5 m.
- A player inside the near radius across a seam is visible, with staleness
  p95 at most 250 ms.
- Every zone holds the M13 uniform bars for its own population.
- After one zone database is restarted, its players return at their last
  saved position.
- An eight-zone, 1,000-bot run is recorded as a diagnostic.

## M18: Editor data model

**Track:** Editor/Data. **Depends on:** M12. Carries old Tasks 52 and 54, and
the runtime fix from old Task 45. Editor work follows
[`docs/EDITOR-UX.md`](../EDITOR-UX.md).

**Goal:** the editor is driven by data it can describe: components by a
schema, prefabs by overrides, game data by typed tables.

**Tasks known now, in order:**

1. **M18.1 Plugin resources on every world.** Plugin-staged resources
   (`GraphPlanCache`, `CurveCache`, `GraphLogSink`) reach only the startup
   world, so graphs never run in a scene opened in a tab. Install them in
   `fresh_scene_world`. Test: a scene opened in a second tab ticks
   `runner_demo.graph`.
2. **M18.2 Component schema and Inspector undo** (old Task 54-A). One
   registry of components and fields (type, range, group, flags), fed by the
   engine, `game_shared` and plugins. The Inspector is drawn from it, and
   every edit, add and remove is a labelled command in `CommandHistory`. The
   presence bit field goes. This also lets exports strip `physics_rapier`.
3. **Prefab variants and nested prefabs** (old Task 52): an instance keeps a
   link to its source, overrides are per-field differences against the
   schema, with apply and revert.
4. **Data assets, data tables and gameplay tags.** Tables are typed RON with
   row types in a shared crate, edited in a grid, imported from and exported
   to CSV. At deploy they are published as rows into SpacetimeDB through an
   owner-only reducer with a content hash; the same source is cooked for
   offline play. The M7 ability roster moves into a table. The publish
   reducer and the roster move touch `server/`, so they go in as a hot-path
   PR agreed with the Server track.
5. **Terrain brushes**, after the terrain runtime in M16: sculpt and paint
   modes, brush size, falloff and strength, weight layers.
6. **The rest of old Task 54:** undo for the remaining editor operations,
   multi-select and box select, global search, remaining preferences.
7. **Surface upgrades from `docs/EDITOR-UX.md`:** outliner folders with
   visibility and lock columns, content-browser filter chips, a snapping bar
   in the viewport, Eject, a command palette that covers assets and
   entities, tooltips and F1 pages generated from the schema.

**Demo:** a replay script edits a component, overrides a prefab field,
changes a table row and publishes it, with a golden image at each step.

**Gate:**
- Every registered component round-trips through the schema, and for every
  one of them an Inspector edit, add and remove is one undo entry that
  restores identical bytes.
- A component added in `game_shared` appears in Add Component with no editor
  change.
- Prefabs nest three deep; editing a base prefab updates 100 instances and
  keeps their overrides.
- A 10,000-row table lays out only the visible rows; CSV export then import
  is lossless; publishing unchanged data is a no-op by hash; changing an
  ability cooldown needs no module republish.
- A scripted brush stroke matches its golden heightfield, undo restores
  identical bytes, and only the touched cells re-cook.
- Every surface in `docs/EDITOR-UX.md` that this milestone touches has a
  golden image.

## M19: Offline slice

**Track:** Editor/Data. **Depends on:** M16 and M18. Carries old Tasks 42,
43, 55 and 56, and the gameplay node API of old Task 45.

**Goal:** a small offline game that can be played from start menu to a saved
and reloaded world, with no server.

**Scope notes:**
- Saves are local, versioned files written from the ECS and keyed by stable
  ids, as a difference against the cooked world. `game_shared` runs
  in-process. No bundled database.
- Navigation: a navmesh baked per cell and streamed with it, path queries
  and agents. The query side lives in `game_shared` and passes the wasm32
  check, because AI runs on the server in multiplayer.
- Game UI: a `.ui` asset on `crusty-gui` with a designer tab (hierarchy,
  canvas, style inspector, anchors), data binding, and the loading screen
  and fade that scene transitions need.
- Gameplay nodes: component get and set, physics queries, spawn and despawn,
  sound, the animation parameter bridge, timers; `event_input_action` gains
  Released, Held and an analog value with a migration; a CI check that
  server-realm nodes have no engine dependency.
- The animation content ledger closes here: jump, fall, land and cast clips,
  strafing.

**Demo:** a replay script plays the slice on lavapipe: menu, new game, walk,
an NPC follows a path, save, quit, load.

**Gate:**
- After save, quit and load, every entity with a stable id equals its saved
  state, and saving again produces an identical file.
- A save written by format version 1 loads under version 2 through a
  migration test.
- 200 agents path across streamed cells with no failed query; the navigation
  crate passes the wasm32 check.
- The HUD, the menu and the loading screen are `.ui` assets with no layout
  code in Rust.
- The slice's gameplay hooks are graphs, with no new Rust.

## M20: Global illumination

**Track:** Render/World. **Depends on:** M16. Carries the lighting half of
old Task 49.

**Goal:** indirect light that follows time of day in a streamed world.

**Decided now:** the technique is irradiance probe volumes. Hardware ray
tracing is used only to update probes faster, behind a player setting.
Image-based lighting from the sky and reflection probes land here too.

**First task, a spike:** choose how probes are updated, on an indoor and an
outdoor fixture. The candidates are probes captured at cook time and relit
at run time, baked probes per time-of-day keyframe streamed with cells, and
dynamic compute updates.

**Gate, fixed before the spike runs:**
- Tier 2, at 1080p on the RTX 5080: probe update and sampling together at
  most 2.0 ms.
- Probe memory at most 256 MB on the GPU for the loaded region, inside the
  3 GB cap.
- Indoor fixture (a closed room, sun outside): mean interior irradiance at
  most 2% of the exterior's, and no interior pixel above 5%.
- Outdoor fixture: total indirect energy within 10% of a converged
  high-density reference.
- Streaming: with the camera stopped, a cell arriving changes mean frame
  luminance by at most 2%.
- The floor-preset result is recorded as a diagnostic.

---

## Old task numbers

| Old task | New home |
|---|---|
| 39.5 Asset and systems editor windows | Closed as an open item; remaining window types arrive with the asset editors in M18 |
| 42 Save/load | M19 |
| 43 Scene transitions | M19, with the game UI |
| 44 Asset cooking and streaming | M16 |
| 45 Visual scripting tail | Runtime fix → M18.1; gameplay node API → M19; editor polish → parked with 45.5 |
| 45.5 Node graph editor v2 | Parked |
| 46 Terrain | Runtime → M16; brushes → M18 |
| 47 Sky and atmosphere | M15 |
| 48 Cascaded shadows | M15 |
| 49 Lighting, IBL and GI | Point and spot lights with culling → M15; image-based lighting and GI → M20 |
| 50 Material editor | Unscheduled until bindless materials (M14) and shader cooking (M16) exist |
| 51 VFX graph | Parked |
| 52 Prefab variants | M18 |
| 53 Audio graph | Parked |
| 54-A Component schema and Inspector undo | M18.2 |
| 54 Editor workflow polish | M18 |
| 55 In-game UI framework | M19 |
| 56 Navigation and AI | M19 |
| 57 Behaviour tree editor | Parked |
| 58 Parallel ECS | Early half → M12.6; the parallel executor when a profile asks for it |
| 58.5 Multi-window viewport | Parked |
| 60 Production hardening and ship a game | Retired as an umbrella. The proof is the two slices: MMO in M17, offline in M19 |

## Parked

Not scheduled. Each keeps its old number. The full original text is in git
history (`git show 6b9e008:docs/roadmap/ROADMAP.md`).

- **45.5 Node graph editor v2.** The backlog is the deferred ledger in
  `docs/mockup/AUDIT.md` and `docs/mockup/AUDIT-2026-08.md`. Start by
  splitting `graph_editor_crusty.rs` (15,690 lines) into draw, interaction
  and menu modules. Also here: array constants on canvas, an expression
  node, separate warning and error badges, per-scope bookmarks.
- **51 VFX graph.** Compiles a particle graph to the compute kernel of the
  existing particle system. Needs the material editor's code generation
  first.
- **53 Audio graph.** A graph compiled to a Kira effect chain; parameters
  follow the animation-graph pattern.
- **57 Behaviour tree editor.** A graph domain over the M19 navigation and
  AI runtime; the tree must compile in `game_shared`.
- **58.5 Multi-window viewport.** A viewport in its own OS window needs a
  second swapchain and touches the render-thread contract.

## Unscheduled

Wanted, with no milestone yet.

- **Virtual geometry and virtual texturing.** Last in the rendering order;
  they pay off only once everything before them exists.
- **50 Material editor.** Its generated code must target the bindless
  material layout, and packaged builds need cooked shaders.
- **Parallel system executor.** The second half of old Task 58.
- **Server-side NPCs at scale.** After M17 and M19.
- **Texture streaming.** After cooking in M16.
- **Hardening:** a crash handler with a report file, fallbacks for failed
  asset loads.
- **Lua scripting, a UI graph, motion matching, graphs running inside the
  SpacetimeDB module.** Only when a concrete need appears. The CI check that
  keeps server-side graph execution possible stays.

## Open follow-ups

Deferred by finished tasks; the full ledgers are in COMPLETED.md.

| Follow-up | Home |
|---|---|
| Inspector edits bypass undo | M18.2 |
| Plugin-staged resources reach only the startup world | M18.1 |
| `event_input_action` has only a Pressed output | M19 |
| Animation content: jump, fall, land and cast clips, strafing, FK/IK split, pelvis-drop cap, additive layers | M19 |
| Server ceiling of about 150 movers | M13 |
| Graph plan cache is invalidated wholesale | M19, with the gameplay nodes |
| `physics_rapier` cannot be stripped from exports | M18.2 |
| Play As Listen Server shows nothing in the console while the module builds, up to minutes the first time; the build dialog streams the same command | M18 |
| `game_client/src/app.rs` is 9,514 lines | Split when a milestone next changes it substantially |
| The Rust toolchain is pinned to 1.100.1 in `rust-toolchain.toml` | Upgrade in a PR of its own that also fixes the new lints |
| A headless run has no audio at all; Kira's mock backend would keep audio emitters ticking | The first replay that needs audio state (none in M11.4) |
| No Duplicate in the editor has an undo entry | M18.2 |
| A replay has no raw mouse-look step, and `ViewportClick` has nothing to select: the editor viewport has no click-to-select | M18, with viewport picking |
| The Linux check fails for every PR the day Ubuntu updates `mesa-vulkan-drivers`, until a re-bless PR merges | Owner: accept, or install the recorded package in CI |
| `verify` and `smoke` pass on a real GPU (RTX 5080, driver 621.47, Windows; every counter matches), but only when someone runs them there. CI has lavapipe only | The first run of `gpu.yml`, once the owner registers the runner |
| `verify` has no time limit per scenario: a client that hangs is stopped only by the CI step's timeout | The first hang |
| Only `game_client`'s tests fail without a Vulkan device (`CRUSTY_REQUIRE_GPU_TESTS`); the engine's and `crusty-gui`'s skip quietly. On the Windows job the install script guarantees the device; on Linux nothing does | The next change to those tests' helpers (they are in the Render/World and Editor/Data tracks) |
| A client keeps one login per module name for all servers that are not on this machine, and deletes it when a server refuses it: joining a second one with the same module name loses the first one's player | M17, before players have accounts on more than one server |
| `scripts/export_windows.ps1` rewrites tracked files (`build/export/`, a collision manifest), so an export leaves the checkout changed | The next change to the export |
| The Windows job runs on `windows-latest`, a label GitHub moves (Windows Server 2025 with Visual Studio 2026 today); the Linux job is pinned | The day the label moves and the job breaks |
| The Windows job downloads a fixed Vulkan SDK and lavapipe. A newer SDK brings a newer validation layer, which may report errors the old one did not | A PR of its own when either is raised |
| A capture shows the Assets grid with one tile and no long list. A hash-ordered list in a panel no scenario captures would go unnoticed | The first scenario that captures that panel |
| Named, but opened by no test (the list is in `docs/KNOWLEDGE.md` ▸ Replay Gotchas ▸ "What no test opens"): a plugin's panel, parts of the graph editor that need a running graph or a key that does not fire, the Animation Player | M18, when those surfaces are next changed |
| Shift with a letter never fires a shortcut: the pressed key arrives as `C`, the keymap binds `c`. Dead in the editor: the graph's Shift+C (comment) and Shift+W/A/S/D (align) | M18 |
| The panel of a carried dock tab is drawn under the pointer with live widgets, so the release can click one of them | M18 |
| In the Scene layout the Assets tab opens in the Hierarchy's narrow column, where its toolbar is clipped | M18 |
| GPU particles take free slots in thread order, so a scene with emitters is not byte-identical between runs | The first golden scenario with particles |
| `--scene` is ignored by the windowed editor | M18 |
| The G-buffer debug views (keys 0 to 5, command palette) set a value that no pass reads, so they show nothing | M15, whose passes need them |
| `cast_shadows`, `receive_shadows` and the material factors of a `MeshRenderer` are saved and editable, but the renderer does not read them | M15 for the shadows; the factors when the Inspector's schema lands (M18) |
| Normal, roughness and occlusion textures load as sRGB. No content has any | M16, with cooked textures |
| The colour picker's pipette can be armed on Linux, where nothing samples the desktop, so it never picks (Escape or right-click still cancels) | M18 |

---

## Settled decisions

The twelve decisions of the 2026-11 audit (keep Vulkano, `hecs` and
SpacetimeDB; rendering order; terrain; saves; data tables; editor references;
authority) are recorded in
[`docs/adr/0003-2026-11-audit-settled-decisions.md`](../adr/0003-2026-11-audit-settled-decisions.md).
Reopen one only with new evidence. Earlier decisions are in `docs/DECISIONS.md`.

---

**Last updated:** 2026-11-28. Rewritten around the two target games after
the 2026-11 audit: milestones M11–M20 replace Tasks 42–60.
