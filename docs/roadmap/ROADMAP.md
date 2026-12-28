# Roadmap

Where the engine is, where it is going, and the milestones that get it there.
It holds goals, scope and gates; the tasks of the unfinished milestones, their
order and what blocks them are in Linear (see
[Order of work and blockers](#order-of-work-and-blockers)). There is no document
per task. An agent's implementation plan goes in its PR description. Finished
work, with its decisions and deferred ledgers, is in [COMPLETED.md](COMPLETED.md).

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
only its own milestone's row and section. For an unfinished milestone the table
only points at Linear: the project whose name starts with its id has the status.
**Depends on**, here and in the sections below, says what a milestone builds on;
the order that binds is the blockers in Linear. Fix this file if the two differ.

| ID | Milestone | Track | Depends on | Status | Claimed |
|---|---|---|---|---|---|
| M11 | Green `main` and the verification harness | Infra | none | ✅ (the GPU job waits for a runner, see [Owner actions](#owner-actions)) | [#17](https://github.com/nstoilov99/crusty-engine/pull/17) (M11.1), [#19](https://github.com/nstoilov99/crusty-engine/pull/19) (M11.2), [#22](https://github.com/nstoilov99/crusty-engine/pull/22) (M11.3), [#24](https://github.com/nstoilov99/crusty-engine/pull/24) and [#25](https://github.com/nstoilov99/crusty-engine/pull/25) (M11.4), [#26](https://github.com/nstoilov99/crusty-engine/pull/26) and [#27](https://github.com/nstoilov99/crusty-engine/pull/27) (M11.5), [#29](https://github.com/nstoilov99/crusty-engine/pull/29) and [#30](https://github.com/nstoilov99/crusty-engine/pull/30) (M11.6) |
| M12 | Build diet, upgrades and shared-API changes | Infra | M11 | ✅ | [#31](https://github.com/nstoilov99/crusty-engine/pull/31) (M12.1), [#32](https://github.com/nstoilov99/crusty-engine/pull/32) (M12.2), [#33](https://github.com/nstoilov99/crusty-engine/pull/33) (M12.3), [#34](https://github.com/nstoilov99/crusty-engine/pull/34) (M12.4), [#35](https://github.com/nstoilov99/crusty-engine/pull/35) (M12.5), [#36](https://github.com/nstoilov99/crusty-engine/pull/36) and [#37](https://github.com/nstoilov99/crusty-engine/pull/37) (M12.6) |
| M13 | Server scale I, ending in the 250-player go/no-go | Server | M12 | ✅ **go** | [#40](https://github.com/nstoilov99/crusty-engine/pull/40) (M13.1), [#46](https://github.com/nstoilov99/crusty-engine/pull/46) (M13.2), [#47](https://github.com/nstoilov99/crusty-engine/pull/47) (M13.3), [#49](https://github.com/nstoilov99/crusty-engine/pull/49) (M13.4) |
| M14 | Renderer foundation and GPU-driven rendering | Render/World | M12 | ✅ | [#52](https://github.com/nstoilov99/crusty-engine/pull/52), [#53](https://github.com/nstoilov99/crusty-engine/pull/53), [#54](https://github.com/nstoilov99/crusty-engine/pull/54), [#55](https://github.com/nstoilov99/crusty-engine/pull/55), [#56](https://github.com/nstoilov99/crusty-engine/pull/56) (M14.1), [#57](https://github.com/nstoilov99/crusty-engine/pull/57), [#58](https://github.com/nstoilov99/crusty-engine/pull/58), [#59](https://github.com/nstoilov99/crusty-engine/pull/59) (M14.2), [#60](https://github.com/nstoilov99/crusty-engine/pull/60), [#61](https://github.com/nstoilov99/crusty-engine/pull/61) (M14.3), [#69](https://github.com/nstoilov99/crusty-engine/pull/69), [#70](https://github.com/nstoilov99/crusty-engine/pull/70) (M14.4), [#71](https://github.com/nstoilov99/crusty-engine/pull/71) (M14.5), [#72](https://github.com/nstoilov99/crusty-engine/pull/72) (M14.6) |
| M15 | Clustered lights, cascaded shadows, sky and fog | Render/World | M14 | in Linear | [#76](https://github.com/nstoilov99/crusty-engine/pull/76) (plan), [#78](https://github.com/nstoilov99/crusty-engine/pull/78) (M15.1) |
| M16 | World: camera-relative rendering, level of detail, terrain, cooking, anti-aliasing and upscaling | Render/World | M15 | in Linear | |
| M17 | Server scale II: zone databases, handoff, the MMO slice | Server | M13 | in Linear | [#103](https://github.com/nstoilov99/crusty-engine/pull/103) (plan) |
| M18 | Editor data model | Editor/Data | M12 | in Linear | |
| M19 | Offline slice: saves, navigation, game UI, gameplay nodes | Editor/Data | M16, M18 | in Linear | |
| M20 | Global illumination | Render/World | M16 | in Linear | |
| M21 | Claw, the scripting language | Editor/Data | M18.2 (the prototype: none) | 🚧 M21.1 done, the rest after M18.2 | [#65](https://github.com/nstoilov99/crusty-engine/pull/65) (M21.1) |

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
| **Render/World** | M14 → M15 → M16 → M20 | `engine/src/engine/{core,rendering,camera,world}`, shaders, the terrain runtime |
| **Editor/Data** | M18 → M19, M21 | `engine/src/engine/editor`, `crates/crusty-gui`, `crates/claw`, the graph crates, scenes, prefabs, assets |
| **World tooling** (optional fifth agent) | world-tooling tasks of M16, the follow-up ledger | `tools/greybox_gen`, `tools/collision_cooker`, the terrain bake tool, asset cooking |

The world-tooling role shares no files with the renderer; without a fifth
agent, Render/World takes those paths.

**What may run at the same time:**

1. M11, then M12. Nothing runs beside them, because they change CI, the
   manifests and APIs every crate uses.
2. After M12: M13, M14 and M18 together.
3. Then M17, M15 → M16, and M18 → M19 together.
4. M20 last.
5. M21.1, the Claw prototype, beside anything; the rest of M21 after M18.2.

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

### Order of work and blockers

Linear (team `CRU`) holds what is done when. Each unfinished milestone is a
project there, named `M15: …`, with a planning issue, one issue per task and a
close-out issue. "Blocked by" links give the order, across milestones too: a
milestone's close-out blocks the planning of the milestones that need it.

1. **An issue with an open blocker does not start.** Only the owner may decide to
   skip a blocker. Then remove the link and write the reason in a comment.
2. **Work that gets more expensive if a milestone goes first blocks that
   milestone's planning issue.** Whoever finds such work (an audit, a review, a
   finished task) adds the link in the same piece of work. A sentence like "do this
   before M15" in an issue or a PR is not enough: nobody sees it in time. Work that
   costs the same later gets no link, or every milestone waits for small fixes.
3. **Bugs and suggestions that belong to a milestone go into its project.** The
   planning issue decides for each: fix it first (it then blocks the first task),
   make it part of a task, or move it out with a comment that says why.
4. **A milestone closes when its gate is met and its project has no other open
   issue.** The PR that moves its last section to `COMPLETED.md` says `Fixes` for
   the close-out issue. That frees the planning of the milestones that need it.

Each fact has one home. Status, order, blockers and bugs are in Linear. Goals,
scope, design and gates are here. This file does not list a milestone's issues:
read its Linear project before you expand or start it. Name an issue here
(`CRU-97`) only where a goal or a gate depends on it. On the agent server,
`~/agent-board/ready.sh M15` lists the open issues of a milestone and what each one
waits for.

### How much detail each milestone has

M11 to M15 were fully specified before they began: every task had a goal,
scope, what is out of scope, dependencies, acceptance and how to verify it.

M16 to M21 are outlines: goal, demo, dependencies and the numeric gate. The
scope is left open; the gate is not. The agent that starts one of them first
expands it in this file to the level of M11–M15, as a docs-only PR that gets
a council review (`council` skill) and merges before that milestone's first
code PR. It then creates the tasks and their blockers in Linear. An expansion may
tighten a gate. Loosening or replacing a gate needs the owner's approval,
recorded in that PR.

### Verification

Agents build on Ubuntu with no GPU. Everything below must also run on
Windows.

- **The harness (M11)** is how an agent checks its own work: a surfaceless
  offscreen mode for the client and the editor, fixed time step and seed,
  frame capture to PNG, golden-image comparison, input replay, and UI
  automation that finds widgets by stable id. Image goldens are compared on
  Linux with Mesa's CPU Vulkan driver (lavapipe), which is the reference
  platform. The agent machine and CI use the same pinned Mesa version.
- **Golden tolerance**, in the gates of the milestones: at most 0.05% of the
  pixels differ by more than 2 of 255 in a channel; in a scenario,
  `tolerance: (channel: 2, fraction: 0.0005)`. Goldens that no gate names stay
  exact.
- **New automation is one Rust program**, `cargo xtask <command>` in
  `tools/xtask`, so there is a single implementation for both systems. The
  existing paired `.sh` / `.ps1` scripts stay.
- **Every PR states what was verified live, what is proven by tests, and
  what was not run.**

Performance is accepted in three tiers, on fixed scenes and camera paths:

| Tier | Where | What it checks | Gate? |
|---|---|---|---|
| 1 | CPU Vulkan, every PR (the local gate, and CI when it runs) | Counters: draw and indirect calls, triangles submitted and after culling, culled fraction, lights per cluster, GPU memory (at most 3 GB at the floor preset). CPU frame and record time are reported. | Counters are hard gates; times are not |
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

1. The branch up to date with `main`, and its head commit green on Linux and
   on Windows: by the full local gate on both, or by CI for a big change
   (both below).
2. The plan and the acceptance checklist in the description, with proof for
   each item.
3. Harness output, once the relevant harness exists and exercises the
   change: counters JSON, screenshots for visual changes, the bot table for
   server changes, the RTX 5080 result for performance changes.
4. A table separating verified live, proven by tests, and not run.
5. An independent review, with each finding fixed or dismissed in writing.
6. No test deleted or loosened. Every new dependency justified in one line.
7. The roadmap updated in the same PR, and the issue in Linear named in the
   description (`Part of CRU-97`; in the
   task's last PR `Fixes CRU-97`, which closes it on merge).

**CI runs only for the `run-ci` label.** Add it for a big change: a finished
feature, a change across several engine subsystems, or a toolchain or
dependency upgrade. Leave it off everything else.

- Add it last, once the review findings are fixed and the branch is up to
  date. It covers one commit: a new commit takes it off, and adding it again
  runs CI again. After a push, wait until the old label is gone (seconds):
  GitHub ignores adding a label that is still there, so CI would not start.
- Leave it on when merging. CI then also runs on `main`, which refreshes the
  build cache that later runs start from.

**Without the label the full local gate runs on both systems**, on the head
commit, and the PR gives the result of each:

- Linux: `bash scripts/ci_local.sh` on the agent server.
- Windows: `pwsh scripts/ci_local.ps1` on the owner's desktop, in a worktree
  of its own. It uses the whole machine and opens two windows, so never start
  it while a game is running: wait and look again later. If the desktop
  cannot be reached, say so in the PR and leave the merge to the owner.

GitHub shows a PR without the label as green although nothing built it. That
is not evidence for item 1: before a merge, the PR description must name the
head commit and its result on each system.

### Closing a task

The task's own PR moves its section from this file to COMPLETED.md, with
the date, the decisions taken, the acceptance results and a deferred ledger,
so that nothing is left to do after the merge. The `roadmap-task` skill lists
every file a close-out touches.

### Owner actions

Only the owner can do these. Agents work around them until they are done.

| Action | Needed by |
|---|---|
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

**Demo:** `cargo xtask server-gate --runs 3 --soak` runs the gate and prints its
tables with a pass or fail on each line.

**Decision (2026-12-26): go.** 250 players hold every bar, spread out and in one
place, where each sees all others. An area holds 250; there is no layering, no
native movement worker, and M17 keeps its place. The tables and the bars are in
the [close-out of M13.4](COMPLETED.md#m134-the-gate).

**Done:** M13.1 One command measures the gate
([close-out](COMPLETED.md#m131-one-command-measures-the-gate)); M13.2 Tick cost
([close-out](COMPLETED.md#m132-tick-cost)); M13.3 Replication writes
([close-out](COMPLETED.md#m133-replication-writes)); M13.4 The gate
([close-out](COMPLETED.md#m134-the-gate)).

---

## M14: Renderer foundation and GPU-driven rendering

**Track:** Render/World. **Depends on:** M12.

**Goal:** the renderer draws a scene of any size in a fixed, small number of
draw calls, and nothing in it depends on distance from the world origin.

**Demo:** the harness captures a 10,000-object scene and the existing
goldens with the new path.

**Gate:** met; the numbers are in the
[close-out of M14.6](COMPLETED.md#m146-velocity-and-jitter).

**Done:** M14.1 Scenes and numbers of the old renderer
([close-out](COMPLETED.md#m141-scenes-and-numbers-of-the-old-renderer)); M14.2
Position from depth ([close-out](COMPLETED.md#m142-position-from-depth)); M14.3
Shared geometry ([close-out](COMPLETED.md#m143-shared-geometry)); M14.4 Bindless
materials ([close-out](COMPLETED.md#m144-bindless-materials)); M14.5 GPU culling
and indirect draws ([close-out](COMPLETED.md#m145-gpu-culling-and-indirect-draws));
M14.6 Velocity and jitter ([close-out](COMPLETED.md#m146-velocity-and-jitter)).

---

## M15: Clustered lights, cascaded shadows, sky and fog

**Track:** Render/World. **Depends on:** M14. Carries old Tasks 47 and 48
and the light-culling half of 49.

**Goal:** many lights, sun shadows that hold over a long view distance, and
an outdoor scene that looks like one.

**What it replaces:** the one shadow box of ±50 m becomes four cascades; the
lighting pass, which knows one directional light, also reads point and spot
lights from clusters; the black background becomes a sky, and the constant
ambient light comes from it. Kept as they are: the G-buffer, the render thread
and its packets, and the culling passes, which get more views.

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

**What the gate's words mean:**
- **`bench_lights`:** the boxes of `bench_10k` at night, under a dim directional
  light with shadows, with 768 point and 256 spot lights from a fixed seed. All
  1,024 go to the GPU in every frame. In the captured frame at least 500 of them
  reach into the view and some cluster holds at least 16.
- **At most 64 lights in any cluster:** a cluster has room for all 1,024 and leaves none
  out, so the count hides nothing.
- **Shadow draw calls** are compared in every scenario of `verify`, not only in
  one. There is one call for each block and view, so this holds by itself; that each
  cascade draws the right casters is shown by the counters and tests of M15.2.
- **The shadow term does not change:** with the sun held still, at fixed points in
  every cascade and in the bands between them. Two causes of change remain with any
  cascades; the owner approved limits for them on 2026-12-27. A sample is one point
  at one step of the camera, against the same point one step before; the term runs from
  0 to 1.
  *Rounding:* at most 0.5% of the samples differ by more than 1/255, and none by more
  than 0.05. *The bands,* where one cascade fades into the next and which move with the
  camera: besides that, at most 0.01 for each texel that the inner box moves. Turning
  the camera changes nothing at all.
- **Lighting** in tier 2 is the assignment to clusters and the lighting pass, with
  the sun's shadows on. **Four cascades** is the sum of the shadow passes. **Sky
  and fog** is the sky's own passes and what the lighting pass takes longer with
  them than without, in one session, on `greybox`. All are p50; p99 is reported.
- **Tier 2** runs on the owner's RTX 5080 by hand, as for M14. Old scenes take
  longer, with four shadow maps instead of one, so `bench --check` will fail for
  some. Each task lists the old scenes' p50 and p99 before and after. The new
  baseline is blessed at the close-out, once the owner has accepted that list.

**What was found in the code** and shapes the tasks (checked 2026-12-27):
- `render_loop::prepare_light_data` takes the first `DirectionalLight` the ECS
  returns. `PointLight` can be saved and edited, but nothing draws it. There is
  no spot light.
- The shadow box is 100 m wide with texels of 4.9 cm, and is already centred on
  the camera and moved in whole texels. Its depth is not.
- `shadow_bias` counts in the depth of that box, 200 m: 0.005 is up to one metre.
- `GpuCull` takes a list of views, and the lists it writes have a part for each.
  Skinned meshes always count as seen in the shadow view.
- Neither the geometry pass nor the shadow pass culls back faces, and the shadow
  pass must not start to: planes and terrain have one side, and theirs is the
  wrong one today (CRU-150).
- The lighting pass uses four descriptor sets, as many as Vulkan guarantees.
  New buffers go into those sets.
- `InstanceData` has 12 unused bytes and the material target an unused channel:
  room for the two shadow switches.
- Without a surface the lighting pass writes black. `Camera::clear_color` can be
  edited, and no pass uses it.
- Characters off screen are animated at the slowest rate, although their shadows
  may be in the picture.
- `reference_ssao_4km` compares two places that are a whole number of shadow
  texels apart. That has to hold for four texel sizes now.

**Order:** by number.

**Hot paths:** `FramePacket` (M15.1, M15.2, M15.3, M15.5, M15.6), the components in
`engine/src/engine/ecs` with the scene format (M15.2, M15.3, M15.5, M15.6),
`game_client/` (all tasks), and `engine/src/engine/animation` (M15.2). Each
goes first, in a small PR. The Inspector rows, `tools/greybox_gen` and the checks
in `tools/xtask` belong to other tracks; whoever holds them is told before the PR.

### M15.6 Fog, and the whole gate

**Goal:** distance looks like distance, and M15 is measured.

**Scope:**
- Fog in the lighting pass, with a density that falls exponentially with the height
  above a base. It is integrated along the ray by formula, not in steps. Density,
  base and falloff are fields of `Sky`.
- Its colour is the sky's in that direction, without the disc; for a ray that points
  down, the sky's at the horizon on that side. So far ground fades into what is behind
  it.
- The demo: a scenario with the greybox sweep from day to dusk, with fog, and
  `bench_lights` as the night scene.
- The whole gate, measured once more on the RTX 5080, and the new baseline.

**Out of scope:** volumetric fog and light shafts; fog volumes; fog on particles
(M16, with their other work).

**Depends on:** M15.4, M15.5.

**Acceptance:**
- Test on a device: the fog along a ray equals a sum of 10,000 small steps within 1%
  of full fog, for level, steep and upward rays, above, below and across the base.
- Test on a device: a surface in full fog has the colour that the same pixel has
  without the surface, within 2 of 255, for a level ray and for one that points down.
- Density 0 leaves images unchanged, byte for byte.
- Every line of the gate, with its number, in the close-out; GPU memory at most
  3 GB in every scenario with the floor preset.

**Verify:** `cargo xtask verify`; `cargo xtask smoke`; `cargo xtask bench`.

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
  upscalers are out of scope. The velocity target and the jitter exist since
  M14.6; left to do here are particles in that target, grid and debug lines over
  a jittered picture, a camera cut when the own player respawns, and one owner
  for "this frame follows the last one" (M14.6's deferred ledger).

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

**Track:** Server. **Depends on:** M13.

**Goal:** thousands of players in one world, across databases, without the
player noticing a border.

**What it replaces:** one database for the whole world becomes one for each zone, all
from the same module. The collision compiled into the module becomes a table. The client's
one connection becomes one to the zone it is in and one to each neighbour it can see
into. Kept as they are: the movement tick, the three rows of a player, the interest
rings, and a world of one zone, which works as today.

**Demo (the MMO slice):** a packaged client walks across a zone border in
the middle of a fight, among bots, and nothing is lost.

**Gate, on the agent machine:**
- Four zone databases and 500 bots, with one zone held at the 250 players
  M13 supports per area and the rest spread over the others. Each bot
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

**What the gate's words mean:**
- **Zones:** the greybox world, whose manifest already has four zones of 4 × 4 cells
  that meet at the origin. For the eight-zone run each is cut in two.
- **Held at 250:** bots that leave the full zone are replaced by others that enter, so
  it has between 240 and 250 at every sample. 250 is also the most that a zone
  admits: it refuses the next one, and that handoff is rolled back.
- **Active** in a zone is a player who is on its list of those online (`held_intent`).
  **In transit** is a player whom one zone has taken off that list and no zone has put
  on it again.
- **Handoff time** runs from the tick in which the old zone lets go to the first input
  that the new zone applies, both from the servers' rows.
- **Position error at handoff** is the correction that the client's prediction gets
  from the first answer of the new zone. The bots run the same prediction.
- **Near radius** is the ring of 3 × 3 cells around the player.
- **Three runs, every bar in each,** as in M13, and void when other programs used the
  machine.
- **A restart of one zone** is a new publish of its module, which is what ends one database
  and not the server. The whole server is killed (`kill -9`) in a second test.

**What was found** and shapes the tasks (checked 2026-12-28, SpacetimeDB 2.16.3):
- **A call between databases runs exactly once,** also over a crash. In trials with
  `kill -9` none was lost or doubled. Calls through one outbox to one database stay in
  order, with one under way at a time.
  Alone, a call arrives after 5 ms and its result is back after 11 ms. But only one at
  a time makes about 80 a second: the last of 50 queued at once arrives after 0.6 s.
  2.17.0 has up to 16 under way, by its release notes.
- **A new publish of a zone does not disturb the calls to it:** the longest gap was 29 ms.
- **A call cannot be taken back.** While its target does not answer it waits, for ever if
  need be, and those behind it as well.
- **After a start of the server a database sleeps until somebody contacts it,** and its
  calls wait with it.
- Databases can call each other only on one server or cluster.
- A module can call a copy of itself: tried with one module in two databases.
- One login is the same identity in every database of a server. The receiver of a call
  sees the calling database's identity as the sender.
- `client_connected` also runs for a database that calls. Ours would make it an account.
- The client keeps a login for each module name, so it would be somebody else in every
  zone.
- `character_id` comes from a counter in each database, so two zones would give out the same.
- `NetIndex` and the buffers in `game_client/src/replication.rs` use `(entity_id,
  generation)` and leave out `realm_id`, which the identity contract forbids.
- The spawn point is where the four zones meet, and respawning puts a player there from
  any zone.
- Crossing a border always interrupts a cast, because moving does.

**Decisions**
1. **A handoff is one call, and its result ends it.** The old zone takes the player off its
   list and queues `admit_player` with everything the player is, in one transaction.
   The new zone inserts the player. The result deletes the old rows (committed)
   or puts the player back on the list (rolled back). Rejected: a timer in the old zone that
   rolls back. The call may still arrive after it, and then there are two players.
2. **The new zone refuses what is older than 3 s,** so a player is never moved long after
   the fact. A zone hands nobody to a neighbour whose last answer, to a call that is sent
   every second, is older than 2 s: the border is a wall then. If a zone fails with a
   handoff under way, that player waits until it is back; the others play on.
3. **`epoch` and the input numbers travel along.** The client keeps predicting and sends
   what is not yet answered to the new zone. So there is nothing to correct as long
   as a handoff takes less than the 8 inputs (400 ms) that a zone queues.
4. **A border has 4 m of play:** a player is handed over that far outside, so walking along
   it does not bounce. A zone therefore has the collision of its own cells and of
   one ring around them.
5. **The zone that a player left remembers where they went** (`moved_to`). A client that
   starts asks the zone it was in last, and follows. Only the zone with the spawn point
   makes new players. Rejected: a database that lists all players. It would be one more
   write for each handoff, and nobody could play without it.
6. **The client is connected to its neighbours before it crosses,** and reads the cells
   of each zone from that zone. Rejected: copying players at the border into the
   neighbour. At 20 Hz that is far more than calls between databases carry.
7. **SpacetimeDB is upgraded first,** to a release that has several calls under way. If
   50 handoffs at once still take too long there, one call carries all players who leave
   in a tick, and the new zone takes all or none.
8. **Across a seam, the caster's zone checks the caster and the target's zone checks the
   target.** Hits go to the neighbour in one call per tick.

**Order:** by number. M17.4 needs M17.3 only for its tests.

**Hot paths:** `game_client/` (M17.2, M17.3, M17.4). Each goes first, in a small PR.
`tools/xtask` belongs to Infra, and `server-gate` and `host` in it to this track.

**Out of scope:** publishing gameplay tables to zones (M18); NPCs that cross
a border (after M19); zones that split or merge while they run; trade and parties;
zones on several clusters. **Before a server is public**, and not here: the reducers
for tests that anybody may call, and a limit on the size of a call (M13.3's ledger).

### M17.1 One module, many zones

**Goal:** the same module runs as one zone or as four, each with its own part of
the world.

**Scope:**
- SpacetimeDB 2.17 or later, by the steps in `KNOWLEDGE.md`, in a PR of its own. The 50
  calls at once are measured before and after.
- A private table with the collision of a cell in each row, filled by an owner-only
  reducer. The module builds its store from it. `build.rs` embeds no collision any more.
- A public table `zone`: number, database name, cells, and which one this database is.
  `realm_id` is the zone's number. `character_id` starts at a number of the zone's own.
- `cargo xtask host --zones`: reads the zones from the world manifest, publishes
  a database for each, fills its tables, and names its neighbours. It contacts every zone
  after a start, because they sleep until then. Without `--zones` there is one, as today.
- `client_connected` makes no account for a neighbour.
- NPCs belong to the zone of their cell and stay in it.

**Out of scope:** the client, which plays in one zone as before.

**Depends on:** nothing.

**Acceptance:**
- The module without collision in it is smaller by at least the size of the greybox chunks,
  and a zone of four holds only its cells and their ring.
- The WASM parity suite and the 23 live tests pass with collision from the table.
- Publishing the same collision again writes no row, by hash. A client with other
  collision than the zone's is refused, as today.
- uniform-250 on one zone holds the M13 bars, before and after shown.
- After `kill -9` and a start with `host --zones`, all four zones tick without a client.

**Verify:** `cargo xtask host --zones`; live tests; `cargo xtask server-gate uniform-250`.

### M17.2 Seeing across a seam

**Goal:** a player near a border sees the other side as if there were none.

**Scope:**
- The client's login is kept for each server and world, not for each module name.
- `SpacetimeNetClient` holds a connection to the zone it plays in and one to each zone
  that its near ring touches, opened 32 m before and closed 64 m after. Interest
  queries go to the zone that owns the cell. Each connection has its own clock offset.
- The far ring shows what the open connections have.
- Everything that is keyed by `entity_id` gets the zone too, as the contract demands.
- `cargo xtask server-gate` starts several zones, and `net_bots` measures the age of
  players on the other side.

**Out of scope:** crossing.

**Depends on:** M17.1.

**Acceptance:**
- Live test: two players 10 m apart on two sides of a seam, and one in each zone at the corner
  where four meet, see each other, with the right position, hp and death.
- Pacing along a border opens and closes no connection.
- A neighbour that goes away takes its players with it; the client plays on in its own
  zone, and they come back with the neighbour.
- 250 bots within one near radius of a seam: age of the others p95 at most 250 ms.
- With one zone, the live tests and the M13 bars are unchanged.

**Verify:** live tests; `cargo xtask server-gate` with the new scenario; two clients on
two sides, by script.

### M17.3 Handoff

**Goal:** a player crosses a border and loses nothing.

**Scope:**
- `admit_player`, its outbox and its result, by decisions 1 to 4. What travels: identity,
  `character_id`, name, motion state, hp, mana, cooldowns, `epoch`, the last applied input, and
  how many times the player was handed over.
- A private log of transfers in both zones (id, player, state, times), for the audit.
  Rows are removed after 10 minutes.
- `take_over` in the new zone: the client's connection there becomes its session, with
  `epoch` unchanged. Who does not come is offline there.
- `moved_to`, and a client that follows it at login. A login while in transit waits.
- Others see one player who walks on: the client knows them by `character_id` and shows
  the row that was handed over more often.
- Respawning in another zone is a handoff like any other. If that zone is full, the
  player respawns at the spawn point of the zone they died in; each zone has one.
- A login to a full zone is refused, and the client says so.
- `docs/roadmap/M5-WORLD-IDENTITY-CONTRACT.md` § 6 says that `epoch` restarts. It is
  changed first.

**Out of scope:** hits across a seam.

**Depends on:** M17.2.

**Acceptance:**
- Live tests: cross and come back with every field compared; the corner where four zones
  meet; death in one zone and respawn in another; a full zone refuses, and the player
  plays on at the border; the client disconnects in transit and finds its player
  again; two logins at once make one player.
- Live test: the new zone is published anew, and the server killed, with 50 handoffs under way.
  Each ends as one of the two, and no player is missing or there twice.
- 50 players who cross in the same second: handoff p95 at most 500 ms.
- Position error at most 0.5 m, measured by the bots.
- An observer's proxy of a crossing player is neither removed nor made anew.

**Verify:** live tests; a `seams` scenario of `cargo xtask server-gate`.

### M17.4 Fighting across a seam

**Goal:** a border protects nobody.

**Scope:**
- Strike and Nova reach over the border: the caster's zone checks session, mana and cooldown,
  takes the cost and sends the hit with the caster's position. The target's zone checks
  range, line of sight and whether the target lives, by the same code as for its own.
- A Firebolt that crosses is handed to the other zone with its caster and flies on.
- A hit that the other zone refuses costs what a miss costs.
- A target is a zone and an `entity_id`, in the client, the HUD and the reducer.

**Out of scope:** new abilities; anything that heals or helps others.

**Depends on:** M17.3.

**Acceptance:**
- Live tests: each ability across a seam hits, and is refused out of range, behind a wall
  and on a dead target. A Firebolt cast at a player who then crosses, and one whose caster
  crosses, hit or miss as in one zone.
- Killing across a seam: the victim respawns, and both sides see one death.
- 100 bots who fight over a seam: at most one call per tick and neighbour, and both zones hold
  the uniform bars.

**Verify:** live tests; `cargo xtask server-gate` with the new scenario.

### M17.5 The gate

**Goal:** the numbers, and the slice to play.

**Scope:**
- The scenario `zones-500` in `cargo xtask server-gate`, with an audit that joins the
  transfer logs of all zones, and the bars above. M13's gate once more, three runs.
- The two restarts, during that scenario.
- `zones-1000` on eight zones, recorded.
- The packaged client on the owner's PC against four zones and 100 bots, as a script and a
  recording.
- What the owner needs to choose a host: cores, memory and traffic for each zone, what the
  server must allow (all zones on one server or cluster), and the prices of three offers.

**Depends on:** M17.4.

**Acceptance:** every line of the gate, with its number, in the close-out.

**Verify:** `cargo xtask server-gate --runs 3 zones-500`; the recording.

---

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

## M21: Claw, the scripting language

**Track:** Editor/Data. **Depends on:** M18.2, whose component schema it
builds on. The prototype depends on nothing and runs beside other work.

**Goal:** gameplay in a language that reads like C#, runs within 3% of Rust,
changes while the game runs, and shares code between game, graphs and server.
The decisions are in [ADR 0004](../adr/0004-claw-scripting-language.md), the
state of the language in [`docs/CLAW.md`](../CLAW.md).

**Tasks known now, in order:**

1. **M21.1 Prototype,** behind the `claw` feature. One `Door` script has to:
   reload in under 0.5 s with its values kept, on Windows too; run within 3%
   of the same code in Rust; appear as a graph node; report a mistake with
   its line and not crash; share one function with the server module.
   Results: `docs/CLAW.md` ▸ Results. If one is missed, the owner decides
   before more is built.
2. **The language:** `ref`, structs, lists, strings, `await`, events, calls
   between scripts, `using`, several scripts on an entity, and a way to stop
   an endless loop.
3. **Rust and plugins offer components and functions to scripts** through the
   schema of M18.2. `[Edit]` fields in the Inspector, with undo. Marks for
   ranges, groups, tooltips and buttons.
4. **Writing scripts:** a VS Code extension (errors, completion, go to
   definition) from one language server that a script tab inside the editor
   uses too. A setting chooses between the tab and an external program. A
   graph's realm can be chosen in the editor; today a new graph is Shared and
   cannot call a script.
5. **Shipping:** scripts compiled into exported games and into the server
   module, with commands that go through Rust's checks.
6. **Graphs compiled through the same path.** Then a debugger, and a decision
   on how player mods run without a Rust toolchain.

**Demo:** a new gameplay feature, from an empty file to a node in a graph and
a rule on the server, without restarting the editor.

**Gate, fixed by the owner for the prototype:** the five points of M21.1,
measured on the Windows desktop. The owner let the prototype start from this
outline; it is expanded before M21.2 starts.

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
- **Shadows of point and spot lights.** After M15, when an indoor scene needs
  them.
- **Moon and stars.** After M15; nights have only a dim ambient light until then.
- **Parallel system executor.** The second half of old Task 58.
- **Server-side NPCs at scale.** After M17 and M19.
- **Texture streaming.** After cooking in M16.
- **Hardening:** a crash handler with a report file, fallbacks for failed
  asset loads.
- **A UI graph, motion matching, graphs running inside the SpacetimeDB
  module.** Only when a concrete need appears. The CI check that
  keeps server-side graph execution possible stays.

## Open follow-ups

Deferred by finished tasks, and waiting for an occasion instead of a milestone.
A follow-up that belongs to a milestone is an issue in that milestone's Linear
project. The full ledgers are in COMPLETED.md.

| Follow-up | Home |
|---|---|
| `game_client/src/app.rs` is 9,514 lines | Split when a milestone next changes it substantially |
| The Rust toolchain is pinned to 1.100.1 in `rust-toolchain.toml` | Upgrade in a PR of its own that also fixes the new lints |
| A headless run has no audio at all; Kira's mock backend would keep audio emitters ticking | The first replay that needs audio state (none in M11.4) |
| The Linux check fails for every PR the day Ubuntu updates `mesa-vulkan-drivers`, until a re-bless PR merges | Owner: accept, or install the recorded package in CI |
| `verify` and `smoke` pass on a real GPU (RTX 5080, driver 621.47, Windows; every counter matches), but only when someone runs them there. CI has lavapipe only | The first run of `gpu.yml`, once the owner registers the runner |
| `verify` has no time limit per scenario: a client that hangs is stopped only by the CI step's timeout | The first hang |
| `scripts/export_windows.ps1` rewrites tracked files (`build/export/`, a collision manifest), so an export leaves the checkout changed | The next change to the export |
| The Windows job runs on `windows-latest`, a label GitHub moves (Windows Server 2025 with Visual Studio 2026 today); the Linux job is pinned | The day the label moves and the job breaks |
| The Windows job downloads a fixed Vulkan SDK and lavapipe. A newer SDK brings a newer validation layer, which may report errors the old one did not | A PR of its own when either is raised |
| A capture shows the Assets grid with one tile and no long list. A hash-ordered list in a panel no scenario captures would go unnoticed | The first scenario that captures that panel |
| GPU particles take free slots in thread order, so a scene with emitters is not byte-identical between runs | The first golden scenario with particles |
| An exported game probably shows the fallback for every material: materials are read from a content folder on disk, not from the pak | The next change to the export |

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
