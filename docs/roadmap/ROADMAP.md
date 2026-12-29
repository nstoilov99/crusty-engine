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
| M15 | Clustered lights, cascaded shadows, sky and fog | Render/World | M14 | ✅ | [#76](https://github.com/nstoilov99/crusty-engine/pull/76) (plan), [#78](https://github.com/nstoilov99/crusty-engine/pull/78) (M15.1), [#81](https://github.com/nstoilov99/crusty-engine/pull/81), [#83](https://github.com/nstoilov99/crusty-engine/pull/83) (M15.2), [#84](https://github.com/nstoilov99/crusty-engine/pull/84), [#85](https://github.com/nstoilov99/crusty-engine/pull/85) (M15.3), [#86](https://github.com/nstoilov99/crusty-engine/pull/86) (M15.4), [#87](https://github.com/nstoilov99/crusty-engine/pull/87), [#88](https://github.com/nstoilov99/crusty-engine/pull/88) (M15.5), [#89](https://github.com/nstoilov99/crusty-engine/pull/89), [#90](https://github.com/nstoilov99/crusty-engine/pull/90), [#96](https://github.com/nstoilov99/crusty-engine/pull/96) (M15.6) |
| M16 | World: camera-relative rendering, level of detail, terrain, cooking, anti-aliasing and upscaling | Render/World | M15 | in Linear | [#115](https://github.com/nstoilov99/crusty-engine/pull/115) (plan) |
| M17 | Server scale II: zone databases, handoff, the MMO slice | Server | M13 | 🚧 M17.1 done, the rest in Linear | [#103](https://github.com/nstoilov99/crusty-engine/pull/103) (plan), [#105](https://github.com/nstoilov99/crusty-engine/pull/105) and [#106](https://github.com/nstoilov99/crusty-engine/pull/106) (M17.1) |
| M18 | Editor data model: component schema, linked prefabs, tables, brushes | Editor/Data | M12; the brushes: M16.10 | in Linear | [#118](https://github.com/nstoilov99/crusty-engine/pull/118) (plan) |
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
| **Editor/Data** | M18 → M19, M21 | `engine/src/engine/editor`, `crates/crusty-gui`, `crates/claw`, `crates/schema` and `crates/schema_macros` (from M18.2, changes reviewed by the Server track), the graph crates, scenes, prefabs, assets |
| **World tooling** (optional fifth agent) | world-tooling tasks of M16, the follow-up ledger | `tools/greybox_gen`, `tools/collision_cooker`, `tools/pak_tool`, `crates/cook` (from M16.1), `crates/rules` (from M16.2) |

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

M11 to M18 were fully specified before they began: every task had a goal,
scope, what is out of scope, dependencies, acceptance and how to verify it.

M19 to M21 are outlines: goal, demo, dependencies and the numeric gate. The
scope is left open; the gate is not. The agent that starts one of them first
expands it in this file to the level of M11–M18, as a docs-only PR that gets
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
| 2 | The RTX 5080 runner, fixed settings and driver | GPU time per pass, CPU frame time and record time against a committed baseline | Fails at +5% p50 or +10% p99, if also at least 0.005 ms slower |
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

**Track:** Render/World. **Depends on:** M14.

**Goal:** many lights, sun shadows that hold over a long view distance, and
an outdoor scene that looks like one.

**Demo:** a captured day-to-dusk sweep over the greybox world, and a night
scene with 1,024 lights.

**Gate:** met; the numbers are in the
[close-out of M15.6](COMPLETED.md#m156-fog-and-the-whole-gate).

**Done:** M15.1 Debug views and ambient occlusion
([close-out](COMPLETED.md#m151-debug-views-and-ambient-occlusion)); M15.2 Cascaded shadows
([close-out](COMPLETED.md#m152-cascaded-shadows)); M15.3 Point and spot lights
([close-out](COMPLETED.md#m153-point-and-spot-lights)); M15.4 Clusters
([close-out](COMPLETED.md#m154-clusters)); M15.5 Sky and time of day
([close-out](COMPLETED.md#m155-sky-and-time-of-day)); M15.6 Fog, and the whole gate
([close-out](COMPLETED.md#m156-fog-and-the-whole-gate)).

---

## M16: World

**Track:** Render/World, with world tooling for the optional fifth agent.
**Depends on:** M15. Carries old Tasks 44 and 46.

**Goal:** an 8×8 km world that streams, holds its detail budget at any view
distance, and has terrain; then the image is stabilised and upscaled.

**What it replaces:** the one ring of 5 × 5 cells, with nothing behind it, becomes detail near the
camera and coarse sectors to the horizon. Ground made of triangles becomes a heightfield, for
the picture and for collision. The pak that is read whole and lacks half of the content becomes one
that is read by range and has all of it. Kept as they are: the 64 m cells that streaming, interest and
collision share, the G-buffer, the culling passes, and the movement code.

**Demo:** a scripted fly-through of a generated 8×8 km world, captured by
the harness.

**Gate:**
- Fly-through on the fixed path, in the harness: process memory at most
  6 GB; GPU memory at most 3 GB at the floor preset; at most 64 indirect
  draw calls and 3 million triangles submitted per frame at the floor
  preset.
- The same fly-through in real time at 60 m/s on the RTX 5080 runner: no
  frame is missing a cell inside the detail radius. (A fixed-step run on
  lavapipe would pass this trivially.)
- Precision: a close-up of fine geometry placed 16 km from the origin on
  both axes, the far corner of the design limit, matches the same shot at
  the origin within the golden tolerance.
- Terrain collision passes the client and server parity suite.
- Touching one texture re-cooks only what depends on it; the world streams
  from a pak with no pak fully in memory.
- A packaged game starts and shows its scene, with its materials and playing
  animations, from a pak that holds no model source file and no RON content.
- A fresh checkout without an import cache passes `cargo xtask verify` on Linux
  and Windows.
- Anti-aliasing: with a static camera, the converged image has a structural
  similarity of at least 0.95 with a 16× supersampled reference. One second
  after a moving object has passed, the pixels it covered are within the
  golden tolerance of the static background.
- Upsampling at 67% render scale: structural similarity of at least 0.92
  against native-resolution output on the static goldens.
- Tier 2 on the RTX 5080 at 1080p, floor preset, p50 on the fly-through: culling
  at most 0.2 ms, the resolve of anti-aliasing at most 0.3 ms, of upsampling at
  most 0.4 ms, the whole GPU frame at most 3 ms. Streaming on the main thread at most 2 ms
  in the worst frame and 1 ms at p99. The fly-through's baseline is committed.

**What the gate's words mean:**
- **The world:** 128 × 128 cells around the origin, made from a seed by
  `cargo xtask big-world` into `target/`, never committed. At least 200 m between its lowest and highest
  point, and slopes up to 45° in every square kilometre, but smooth: heights 8 m apart are nowhere more than 0.5 m off the ground.
  Each cell has terrain, 16 large props of 2 to 12 m and 64 small ones of 0.3 to 1 m, sizes spread evenly on a logarithmic scale, of
  eight meshes each. A large prop has 1,000 to 1,200 triangles and collision, a small one 100 to 300 and none. Eight materials
  with textures. A test checks these numbers and pins the hash of what the generator makes, one for both systems: it uses no `sin`, `cos`, `acos` or `powf` of
  the system, as `greybox_gen` does not.
- **The fixed path** runs 8 km along the diagonal, 4 km to each side of the origin, at 60 m/s, 2 to 80 m over the
  ground, and turns to look back once. The camera sees 60° from top to bottom at 1920 × 1080; the sun stands at 30°. The harness, `fly` and the
  benchmark take the camera from the same function. The path is 8,000 m, 133.33 s. In the harness a step is 0.25 s, so 533 steps of 15 m and a last one of 5 m, 535 frames with both ends; the numbers of every
  frame count, not only those of the captured ones.
- **Indirect calls** are the calls recorded in all five views, the camera and four cascades, also those that draw nothing. **Triangles** are the
  sum over the commands that the cull wrote for them, read back. That is stricter than the opaque pass alone.
- **Process memory** is the highest resident memory of the client from start to end, as the
  system reports it.
- Words such as sector, geometry block and prop are in `CONTEXT.md`.
- **Detail radius** (called near radius in the outline; M17 uses that word for 3 × 3 cells) is 5 × 5 cells around the submitted camera. A cell counts as **missing** until its own ground (not its sector's, at the level that the cull chose), its
  props, their textures and its collision are all in use in that frame. The list of cells comes from the camera and the
  world's edges, not from what the streamer believes, and a cell behind the camera counts.
- **Level tolerance:** at most 0.5% of the pixels differ by more than 8 of 255.
- **No pak fully in memory:** the client may hold the contents table and what it has loaded.
- **Golden tolerance** at 16 km is that of `reference_ssao_4km`.
- **Supersampled reference:** the average, before bloom and tone mapping, of 16 frames of one frozen instant, at the centres of a 4 × 4 grid inside the pixel, without history,
  with pose, exposure and levels of detail held.
- **Tier 2** runs on the owner's RTX 5080 by hand, as for M14 and M15. So does every item marked "(owner's PC)". The limit for upsampling is that of `floor_67`.

**What was found in the code** and shapes the tasks (checked 2026-12-29):
- **Collision decides the order.** A cell's collision is a triangle mesh with a tree, about 260 KB in
  memory. 16,384 cells are 4 GiB, the whole address space of a WASM module; the client loads all of
  it too, when it connects. The same ground as heights is about 68 MiB.
- `PackedPose` holds 8 km from the origin, so a world around the origin has room.
- One indirect call covers one geometry block in one view, also when the view sees
  nothing. 64 calls are 12 geometry blocks of 24 MiB with five views. A height grid fills their indices first: with today's size, terrain alone
  would need 13 to 15.
- Triangles are decided by the props: 27,000 to 35,000 large ones are in the camera's view. By estimate, levels with a measured error draw 0.7 to 1.0 million for the
  camera. Shadows with M15's third of a texel would draw 2.2 to 4.5 million, with one texel about 1. All of it holds only on ground as smooth as the
  world's definition says: where a sector is 2 m off, both limits break.
- The client compares the hash of the collision manifest's bytes with the server's, and skips the check when the file is missing.
- The server's tests and tools, and those of prediction, read `content/collision/greybox` from the checkout.
- The level of a mesh is chosen for each view, not for each instance, and the camera always
  draws the whole mesh (`gpu_cull.rs`). All instances are written anew in each frame.
- `update_streaming` builds two sets of all cells in every frame.
- A headless run waits for every cell, so it cannot show a late one. Nothing
  measures the client's memory.
- From a pak, the game finds no material, material slot, graph, animation graph, blend space, clip or
  skeleton, because their loaders read the disk. It does not start without `models/Duck.glb`. An
  export that is started from the repository finds them there and seems to work.
- The scene format has types that a compact binary format such as postcard cannot read
  (internally tagged enums, `ron::Value`). MessagePack with field names can: tried on 2026-12-29, all 19 scenes, prefabs, graphs,
  curves and blend spaces in `content/` came back the same, in less than half the size. `greybox.scene` was read in 0.10 ms instead of 0.48.
- All models in `content/` are in version 2 of their format, and none needs the correction
  `was_converted_twice`.
- Textures have one mip, no compression, and load as sRGB whatever they hold.
- Grid, particles, debug lines and the gizmo use absolute positions, and the camera's direction comes
  from a point 1 m ahead: at 16 km that is a pixel off.
- The grid and the debug lines share a framebuffer with the G-buffer's depth, which fixes the
  render size to the output size.
- `vulkano-shaders` 0.35 is the newest release and brings `shaderc` along, whatever the engine does.

**Decisions:** [ADR 0007](../adr/0007-large-world.md) for the world, and
[ADR 0005](../adr/0005-assets-source-cache-and-package.md) for the assets. A "decision" by
number below is one of ADR 0007's.

**Order:** two strands may run side by side: M16.1 to M16.5, the assets, and M16.6 to M16.12, the world, except that
M16.8 needs M16.3 and M16.12 needs M16.5. M16.13 fits anywhere, and M16.14 to M16.16 come last. One agent takes them by number.

**Hot paths:** `engine/src/engine/assets` (M16.1, M16.2, M16.3, M16.5) and the editor (M16.1, M16.2, M16.4, M16.6), both reviewed by the Editor/Data track, `Cargo.lock` (M16.3, M16.5, M16.13), the ECS components with the scene format (M16.12),
`FramePacket` (M16.6, M16.11, M16.12, M16.14, M16.15), `game_shared` (M16.3, M16.7, M16.9), `game_client_net` and `server/` (M16.3, M16.8), all three reviewed by the Server track, which is
at work on M17; `tools/xtask` and `game_client/` (most). Each goes first, in a small PR.

**Out of scope of the milestone:** caves and overhangs; blending ground materials by painted weights, and brushes
(M18.9, M18.10); placing props by hand in the editor; grass that covers the ground; water; roads; occlusion culling;
virtual texturing; hosting the 8 km world on a server, and with it collision that streams to a networked client.

### M16.1 A packaged game that works

**Goal:** what runs in the editor runs from the pak.

**Scope:**
- Every runtime loader reads through `asset_source`: materials, material slots, graphs, subgraphs, curves, animation
  graphs, blend spaces, clips, skeletons. `content_root` becomes part of `asset_source`, and its two functions, `content_root()` and `content_root_path()`, are public only with a new feature,
  `asset-disk`, which `editor` and the tools turn on. So the compiler finds a loader that goes past it, but only when the client is built alone: a build of the whole
  workspace turns the feature on for all. The gate gets that step, `cargo clippy -p game_client`. Without the feature `asset_source` itself still finds the folder,
  for a run without a pak. Today `main`, `app`, `game_setup`, `plugin`, `standalone` and `asset_resolve` in `game_client/src/` ask for the folder; all move over.
- From a pak the game loads the `.mesh`, not its source (M16.3 gives it its last name), and starts without the duck (CRU-172). A path
  that is missing is an error that names it.
- The pak is version 2: read by range through one open file that all threads share, entries aligned to 16 bytes, and
  a hash for each. A pak of another version is refused.
- `cargo xtask package <scene>`: builds the client without the editor and packs it, without a window, on Linux and Windows.
  The code is `crates/cook`, a program that `cargo xtask` runs, as it runs the client, so that xtask itself stays free of the engine, and a library that `game_client` hands to the
  editor for Build Game. The engine does not depend on it, and the game without the editor is built without it. Nothing tracked by Git changes; `build/export` leaves Git.
- `cargo xtask verify --packaged`: runs scenarios from the packaged game in an empty directory. `main` gets a scenario.

**Out of scope:** converting RON; leaving out unused files; Claw scripts (M21); signing and installers.

**Depends on:** nothing in M16. M17's demo needs it.

**Acceptance:**
- `locomotion_demo`, `main` and `greybox` from the package, in a directory without a checkout above it, give the goldens
  of the same scenes from disk, also after the animations have played for a second.
- The game starts from a pak with every `.fbx`, `.glb`, `.gltf` and `.obj` taken out.
- `verify --packaged` fails when a run reads a path that the pak does not have; asking whether one exists is allowed. Test: it fails with one material taken out.
- Test: a read of one entry reads its bytes and nothing else. A cut-off or altered pak gives an error, never a panic.

**Verify:** `cargo xtask package`; `cargo xtask verify --packaged`.

### M16.2 Sources in the project, imports in a cache

**Goal:** a model's source is the asset; what an import makes of it can be deleted at any time.

**Scope:** (ADR 0005, decisions 1, 2 and 5; CRU-175)
- `<source>.import` beside the source, in RON and with a version: import settings, material slots, animation markers.
- Importing copies the source into `content/`. Scenes, graphs and blend spaces name the source (`models/Duck.glb`); a clip
  is `Defeated.fbx#Walk`. The `.import` file records each clip's name and which clip of the source it is; a second one of the same name starts as `#Walk-2`, and the user may
  rename any. A source that no longer has a recorded clip is an error that names it, never another clip in its place. Existing content is moved over.
- A **rule** turns inputs into outputs and says what it read, other files that a source names included. What was read is hashed, so a rule runs
  again only when one of its inputs, its settings or its version changed. An import is the first rule; its results are in `.cache/import/`
  in the project folder, ignored by Git.
- What runs rules is a small crate without the engine, `crates/rules`: hashes, the cache and two processes at once. A rule lives beside what it makes: those for imports in the engine, with the model
  readers, those of the cook in `crates/cook`. The engine has its part only with M16.1's feature `asset-disk`: the packaged game has none. `game_client --import-anim`
  becomes `cargo xtask import-anim`, which runs the program of `crates/cook`, also in `CLAUDE.md`.
- One function in the engine makes what is missing. The editor, the tests, `cargo xtask`, the collision cooker and the package
  call it; two processes that import the same thing at once both end well.
- The correction `was_converted_twice` goes. The greybox meshes stay as they are until M16.8 deletes them.
- The asset browser shows one asset for each source, with Reimport and Show Source File. A changed source
  is imported again while the editor runs.

**Out of scope:** several assets out of one source; Git LFS. When the sources pass 200 MB together or one passes 50 MB,
that decision goes to the owner.

**Depends on:** M16.1.

**Acceptance:**
- Deleting the cache changes nothing but the time of the next start, in the editor and in `cargo xtask verify`.
- Models that collide import to the same bytes on Linux and Windows, by a hash in a test. (Clips may differ in the last bit: the
  FBX reader uses the system's sine.)
- Markers, slots and clip names survive deleting the cache, a reimport and a changed source, also one with its clips in another order.
- `cargo tree -p game_client` shows neither `crates/rules` nor a reader for FBX, glTF or OBJ; the gate checks it.
- CI passes from a fresh checkout on both systems.

**Verify:** `cargo xtask verify` after deleting `.cache/`.

### M16.3 The cook

**Goal:** the package has what the game uses, in the form the game reads fastest, and a small change costs little.

**Scope:** (ADR 0005, decision 3; CRU-173, CRU-174)
- One cook in M16.1's `crates/cook`, used by `cargo xtask`, the package and the editor, on M16.2's `crates/rules`. Results are in `.cache/cook/`. It holds every rule of the cook and the writer of the pak, takes over
  `tools/collision_cooker`, and asks the engine for imports. The editor reaches the cook's rules only through what `game_client` hands it.
- Collision becomes a rule, and the committed cooks of `demo` and `main` leave Git (CRU-145). That of `greybox` stays: the
  server's tests and tools read it from the checkout. The gate checks on both systems that the cook gives the same bytes.
- Client and server agree on one **collision hash**, over the sorted cells and their own hashes, from one function in `game_shared`. It no longer hashes the manifest's
  bytes, which differ between RON and binary. A client without the manifest is an error, not a skipped check. `.gitattributes` pins all text content to `eol=lf`.
- No rule uses the system's `sin`, `cos`, `acos` or `powf`, which differ between Linux and Windows, except the FBX reader for clips.
- All RON content becomes MessagePack with field names, through the serde types that exist, behind a header with kind and version. The runtime reads both
  forms by the header. RON stays what the editor saves.
- The pak starts from the scenes of the build and follows what they name. What only code or a graph names by path
  goes into a list in `project.ron`. Scenes keep naming the source; the import of `models/Duck.glb`
  is `models/Duck.glb.mesh` in the pak, that of a clip `Defeated.fbx#Walk.anim`, and `asset_source` maps one to the other in one place. The cook prints what it left out and why each file is in.

**Out of scope:** cooking on several machines; downloading content; patches.

**Depends on:** M16.2. The Server track reviews the change of the hash.

**Acceptance:**
- Test: each of the scene format's components, and every file in `content/`, is the same after RON → binary → value.
- The pak of `main` holds no source file and no RON content, and `verify --packaged` passes with it.
- Touching one texture runs its rule and the pak's, and no other; until M16.5 that rule is a copy. A second cook without a change runs none and takes at most 2 s for `content/`.
- Two cooks from nothing give the same pak, byte for byte. The collision hash of each scene is the same on Linux and on a Windows
  checkout: a test on both compares each scene's with the one written down for it. A packaged Windows client joins a Linux server (owner's PC).
- A cook that is killed at any moment leaves nothing that a later one trusts wrongly.

**Verify:** `cargo xtask cook --explain`; `cargo xtask verify --packaged`.

### M16.4 One file for input

**Goal:** what a key does is written in one place.

**Scope:** `content/input/default.input` holds actions and mapping contexts, and Project Settings edits it. It replaces
`config/input_actions.ron`, the defaults in code and the `.inputaction` and `.mappingcontext` files that nothing at run time
reads. (Decides CRU-77 and CRU-167.)

**Out of scope:** keys that a player changes. They will go to a file in the user's folder, with the screen that changes them.

**Depends on:** M16.3.

**Acceptance:**
- The packaged game moves and jumps with the keys of that file.
- A key changed in Project Settings works in Play without a restart. Every action of today is in the file, by a test.

**Verify:** `cargo test`; `cargo xtask smoke`.

### M16.5 Textures

**Goal:** textures that are sharp far away, take a third of the memory, and leave when nobody uses them.

**Scope:**
- A rule of the cook: mips, and BC7 for colour, BC5 for normals, BC4 or BC7 for what else holds data. What a texture holds follows from the
  material's slot, or its `.import` file (CRU-133). Colour is sRGB, everything else linear. A file used as both is cooked twice.
  BC5 stores two directions of a normal, and the shader works out the third.
- The editor shows the source at once and the cooked one when it is there.
- The runtime uploads cooked blocks as they are, without waiting for the GPU. Filtering is anisotropic, 8 times at the floor preset. The device
  is asked for both features, and a card without them is refused with a clear message.
- A texture and a material have owners and leave with the last one; their places in the descriptor array are used again after the frames in
  flight (CRU-134). The material of a missing texture says so.
- The image compressor is chosen in the task. It has to run without a GPU and give the same bytes on both systems.

**Out of scope:** streaming single mips; virtual texturing; more than 4,096 textures at once.

**Depends on:** M16.3.

**Acceptance:**
- Each format against its source: at least 38 dB for colour, and normals within 2° on average.
- A normal map lights a sphere as the formula says; the same map loaded as sRGB fails the test.
- 100 changes between two scenes leave GPU memory as after the first.
- Every golden with a texture changes, once, in one PR that shows them before and after.
- Touching one texture runs its rule and the pak's, and no other.

**Verify:** `cargo xtask verify`; `cargo xtask cook --explain`.

### M16.6 Precision to 16 km

**Goal:** nothing shakes, however far from the origin it is.

**Scope:**
- Particles, grid, debug lines, the gizmo and the planes of the cull are relative to the camera on the GPU. Particles are simulated relative to
  their emitter: at 16,000 m a step of `f32` is 1 mm, and from 16,384 m on it is 2, and a slow one would stand still. When the emitter moves, those in the air stay where they are in the world.
- The camera has a direction instead of a target. `--offset` works for streamed scenes, with `--camera-path` and in the editor.
- Particles get the fog and the sun's colour as surfaces do.

**Out of scope:** simulation in `f64`; a movable origin.

**Depends on:** nothing in M16.

**Acceptance:**
- Scenario `reference_16km`: a close-up of fine geometry, one emitter with slow particles, and debug lines, 16,000 m away on both axes, against the same shot
  at the origin, within the tolerance of `reference_ssao_4km`. The shadow's texels lie alike in both. The test fails when particles or lines are missing, or when
  the slow particle has not moved.
- Turning the camera by 0.01° at 16 km moves a projected point as at the origin, within 0.05 pixels.

**Verify:** `cargo xtask verify`.

### M16.7 Heights in the shared collision

**Goal:** client and server walk on heights, and nobody can tell.

**Scope:** (decision 2; in `game_shared` alone)
- `.ccol` version 2 with a section for heights; a cell may have heights, triangles or both. A reader of version 1 would skip the
  section and have no ground, so the version goes up and it refuses the file. The new code still reads version 1, and writes it for a cell
  without heights, so the committed collision stays as it is until M16.8.
- `ChunkStore` finds candidates among heights by index, without a tree, and hands the same triangles to the same casts. A square is cut from (x + 1, y) to (x, y + 1),
  as the ground of `greybox` is today: with the other diagonal the recorded traces could not pass. A triangle's id comes
  from its cell, square and half, a prop's from its cell, place in the list and triangle, an entity's from its GUID. From M16.8 on, the top two bits say which of the three it is. Today's hash for entities
  uses all 64 bits, so its ids have to change, and M16.8 cooks `greybox` again anyway. Until then nothing may read those bits. A border's triangle has one owner.
- Reading and building a cell is apart from putting it into the store, so that it can happen on another thread.

**Out of scope:** the terrain asset; holes in the ground; streaming collision to a networked client, which loads all of a world as today.

**Depends on:** nothing. The Server track reviews it. The M13 and M17 numbers of a cell change with it; whichever comes second adapts.

**Acceptance:**
- 10,000 seeded sweeps, rays and contacts give the same hit on heights as on a mesh with the same triangles and ids in the same cells, to the last bit,
  also at edges, at corners of four cells and with cells loaded in any order.
- Test: a reader of version 1 refuses the new file.
- The store reports its own size; 64 cells of heights take at most a tenth of the same cells as triangles.

**Verify:** `cargo test -p game_shared`; the wasm32 job.

### M16.8 Terrain

**Goal:** the ground is a heightfield: small to store, one truth for picture and collision, ready for brushes.

**Scope:** (decisions 1 to 3)
- The asset: one file of heights for each sector of 4 × 4 cells, 129 × 129 heights 2 m apart, in `f32`, with a version, one material and room for more
  layers. Sectors share their edges, and the cook refuses two that disagree.
- One rule of the cook makes a cell's collision. The client reads the heights of the whole world when it starts and keeps them. A cell's mesh is built from
  them on a worker thread when it loads, with normals that read one height beyond the edge.
- `greybox_gen` writes the heights of the greybox world; its 64 meshes leave Git, and its committed collision becomes heights.
- In a PR of its own, before: the ground gets darker (CRU-170), and planes, sphere and terrain get their triangles the right way round (CRU-150).

**Out of scope:** several materials on one sector.

**Depends on:** M16.3, M16.7.

**Acceptance:**
- The parity suite passes, native and in WASM on a live server, on the greybox world as heights, with the ten recorded traces **as they are**. If one cannot, the PR names the
  step and the owner decides; the new ids of entities may be a reason, since the lowest id wins a tie. A new trace crosses a cell's and a sector's edge on a slope.
- `uniform-250` holds the M13 bars. Server memory and `move_tick` before and after are reported.
- One changed height cooks only the cells that read it, and gives the same bytes on Linux and Windows. Tests: in the middle, beside an edge, on an edge, on a corner.
- No image of the greybox world changes in the PR that brings the heights, but for shade and shadow on the outermost 2 m of the terrain.

**Verify:** `cargo xtask verify`; live tests; `cargo xtask server-gate uniform-250`.

### M16.9 A world of 16,384 cells, and its measures

**Goal:** the large world exists, and every number of the gate can be read before anything is made faster.

**Scope:**
- `cargo xtask big-world`: terrain and materials from a seed, cooked and packed; `--cells 32` makes a small one. It also makes the sixteen meshes of the props and
  says where each prop stands, though nothing draws them yet.
- Cells are found by coordinate, never by walking a list of all. The manifest is binary, and nothing per frame grows with the number of cells.
- The fixed path as one function. `cargo xtask fly` flies it in real time from the pak, once no cell of the start's detail radius is missing by the gate's words, and never waits after that. The headless flight begins alike. It reports each
  missing cell with the frame and what was late, and the main thread's streaming time, worst and p99, of the raw run.
- `cargo xtask fly --headless` is the harness's run: calls and triangles of every frame, highest GPU and process memory, and the gate's limits, each switched on by the task that meets it.
  It runs by hand, and before a merge that touches streaming, the cull, the cook or the geometry store. `cargo xtask verify` gets three frames of the small world instead.
- Calls come from the counters that the passes have. The readback of commands keeps the number of the geometry block, since two terrain meshes may
  differ in nothing else.
- A test counts triangles, calls and geometry blocks along the whole path on the CPU, from the generated world: its props, and the errors of its sectors and
  levels. M16.10 to M16.12 have to hold it, and it measures size and error as they do.
- The far plane is 12 km, with fog and sky as they are.

**Out of scope:** more than one world at a time; drawing props and loading them (M16.12).

**Depends on:** M16.8. The Server track reviews `world_manifest`, which `host --zones` reads; it keeps one reader for both forms.

**Acceptance:**
- Making the big world takes at most 5 minutes on the agent machine, and after a change to one height at most 5 s without the pak. The small one
  takes at most 20 s.
- `update_streaming` visits the same number of cells in worlds of 1,024 and of 16,384.
- `fly` names the right cells and frames when a test delays, one at a time, a mesh, a texture and a collision, and when one fails to load.
- `fly --headless` fails when one frame that is not captured is over a limit, when a view is missing, when two geometry blocks are swapped, and when the flight is cut short.
- One headless flight takes at most 10 minutes on the agent machine.

**Verify:** `cargo xtask big-world`; `cargo xtask fly`; `cargo xtask fly --headless`.

### M16.10 Sectors to the horizon

**Goal:** flying over 8 km costs the same per frame as standing in 512 m.

**Scope:** (decisions 3 to 5)
- **Sectors** of 4 × 4 cells: far away, a sector draws one mesh with heights 8 m apart, which is always loaded and has the normals of the full heights. All
  of them are built when the game starts, as cells are, and each keeps its measured error to the 2 m heights. Nearer, it draws
  its 16 cells, and switches in one frame once all of them are there. So a late cell is coarse, never a hole.
- A sector switches where its measured error is one pixel, or one texel of a cascade that reaches it, and at 512 m at the least, measured to its nearest point. It switches
  back 64 m farther out.
- Cells and sectors get three coarser levels: each takes every second height, and its error is the largest difference in height to the 2 m heights. Until M16.11 a view chooses one for each mesh,
  as M15 does.
- Edges are closed by **skirts**, for cells and sectors, each as deep as its own error and the largest that a neighbour can show there.
- Loading by sector, in the order of distance; parsing, meshes, collision and trees on worker threads; a budget for the
  main thread that a large mesh cannot exceed.
- A geometry block holds 2^21 indices, twice as many as today: a height grid runs out of indices first.

**Out of scope:** an editor that shows all of the 8 km in detail (it shows sectors and the cells near its camera).

**Depends on:** M16.9.

**Acceptance:**
- Still without props: the headless flight holds the gate's limits for memory and at most 45 indirect calls; the flight in real time has no missing cell and holds the streaming
  times (owner's PC).
- Test on a device: along edges and corners of cells and sectors, with each pair of levels forced, on ridges and in hollows, no background shows, from 1,000 seeded camera positions, also while
  sectors load and leave.
- Where levels and switches are chosen by error, the picture stays within the level tolerance of the full heights, also under a low sun, so that no skirt stands out as a
  wall or throws a shadow. `greybox` shows its whole world now, so its goldens change once.
- With every read delayed by 200 ms: no hole in the picture.
- 100 flights in and out of one area leave GPU memory and entity count as after the first.

**Verify:** `cargo xtask fly`, both ways; `cargo xtask smoke`; `cargo xtask verify`.

### M16.11 Levels of detail

**Goal:** what is far away costs little and looks the same.

**Scope:** (decision 6)
- Every mesh gets up to three coarser levels, lists of indices over its own vertices, each aiming at a quarter of the triangles before it, the last of a large prop at 16 at most. The cook makes them, and
  the same function serves meshes made at run time. Seams of texture, material and hard edges stay.
- A level's error is the **measured** largest distance between its surface and the original's, not the width of the cells that vertices were merged in. The task begins by
  measuring the errors of the big world's props and running M16.9's count with them, before the cull is touched.
- The cull chooses a level **for each instance and view**: the coarsest whose error, times the instance's scale, is at most one pixel for the camera, or one texel in a cascade.
  Pixels are counted at the instance's nearest depth along the view, not at its distance, which is too kind near the picture's edge. Skinned
  meshes keep M15's levels and their third of a texel, since their error is that of the pose they were made in.
- A mesh's levels are commands of their own in each view, with their own part of the list of visible instances. The choice by mesh goes.
- Instances smaller than two pixels are not drawn by the camera, and those smaller than four texels not in a cascade. What the camera leaves out may still cast a shadow.
- The CPU's reference (`IndirectDraws::check`) chooses the same levels.

**Out of scope:** blending between levels; impostors; meshoptimizer, unless the budget below fails.

**Depends on:** M16.10.

**Acceptance:**
- M16.9's count with the big world's props: at most 1.2 million triangles for the camera and 1.3 million for the cascades, anywhere on the path. (Estimated 0.7 to 1.0, and about 1.)
- A ball of 7 m and 1,000 triangles draws at most 50 from 1 km.
- `bench_10k`, `greybox`, a scene of the sixteen prop meshes at many distances, three places of the big world, one of them a hollow that faces the low sun, and the moment of a sector's switch, with levels against without:
  within the level tolerance. If shadows fail it, the ground keeps a third of a texel, or all static meshes take two thirds (about 2.2 million in all).
- M16.10's test on edges passes with the levels that the cull chooses.
- The commands equal the CPU's choice in every scenario, also with one mesh at three sizes in one view.
- `crowd` passes `bench --check` (owner's PC), and `bench_100k` draws at most 3 million triangles over all views instead of 4.1.

**Verify:** `cargo xtask verify`; `cargo xtask bench`.

### M16.12 Props and foliage

**Goal:** a cell can have thousands of things in it without an entity for each.

**Scope:** (decision 7)
- A placed **prop** is a mesh, a material, a place, a turn and a size. It is not an entity, and a script does not find it. A sector has a file with the small ones of its cells; the large ones
  of a world are in one file, which is read at the start.
- They are written to the GPU once, when their file loads, into pages beside the ring that holds what moves, and the culling reads both. The upload goes through the queue of
  `GeometryStore`, not in a frame packet, which may be dropped. Meshes and materials have
  places that stay the same while a prop names them. Each page, and the ring, has a range of its own in the lists of the cull, so that one that leaves shifts no other. The list of what is visible says
  which of the two one is in. Pages, meshes and materials are given back when no frame in flight reads them.
- A prop takes its last place from its own record and the last camera; in the first frame of a page there is no history.
- Large props are always loaded; small ones exist within the distance at which their sector shows its cells.
- Collision: a prop's asset may bring a small collision mesh. The cook puts it into the cell for the props that have one; in the big world the
  large ones do, with at most 20 triangles each, about 40 KB for a cell in memory.
- The big world gets its props. The scene's static entities stay entities.
- Two scenes with foliage in the harness: near the ground, and from 80 m.

**Out of scope:** wind; harvesting or destroying a prop; placing them in the editor.

**Depends on:** M16.5, M16.11.

**Acceptance:**
- The big world with its 1.3 million props: the gate's limits for memory, calls and triangles, in every frame of the path, and no missing cell in real time (owner's PC). It is still made in 5 minutes and flown headless in 10.
- Recording and main thread take the same time with and without the props, within 0.1 ms at p50 (owner's PC).
- Loading and leaving cells 1,000 times leaves no prop and no gap that is never used again. Test: one mesh in two pages and in the ring, the first page
  leaves and is used again while the camera moves; the others keep their ids, levels and velocities, and nothing of the pages that stayed is uploaded again.
- `fly` names the cell when a list of props is late.
- A new trace of the parity suite, over a test cell with props, native and in WASM: a player stands on a rock and is stopped by a tree.

**Verify:** `cargo xtask verify`; `cargo xtask fly`, both ways; `cargo xtask bench` with the new scene `big_world`.

### M16.13 Shaders ahead of time

**Goal:** no C++ compiler project in the build (CRU-101).

**Scope:**
- `cargo xtask shaders` compiles all GLSL with `glslc` to SPIR-V, which is committed. One version of `glslc` is pinned, as Mesa is. The gate on
  Linux compiles them again and compares.
- The Rust types of the shaders' blocks and the pipeline layouts come from that SPIR-V. `vulkano-shaders` does this only with
  `shaderc` in its dependencies, so: the next Vulkano release if it is out by then, and otherwise a build script with a reflection crate.
- The editor's hot reload keeps its three shaders and says so when `glslc` is not installed.
- The files in `deferred/shaders.rs` that no module includes go.

**Out of scope:** another shader language; variants; hot reload of more shaders.

**Depends on:** nothing. It comes before the shaders of M16.14.

**Acceptance:**
- `shaderc`, `shaderc-sys` and `cmake` are gone from `Cargo.lock`, and `CMAKE_POLICY_VERSION_MINIMUM` from every script.
- No image changes. A build from nothing is not slower; both times are reported.
- A checkout without the Vulkan SDK builds and runs.

**Verify:** the full gate on both systems.

### M16.14 Temporal anti-aliasing

**Goal:** edges stand still and look smooth.

**Scope:**
- First the harness, a PR of its own: the supersampled reference of the gate, structural similarity as a comparison with a test against known values, and
  the mask of the pixels that a moving object has covered, made apart from the resolve. Each static golden has a fixed number of frames after which it counts as converged.
- A resolve in the HDR picture after the particles and before bloom: jitter of 8 places, history taken along the velocity, held to the colours
  around it, and thrown away where the last frame's depth says that something else was there.
- **One owner of "this frame follows the last one":** the render thread decides it once for each frame, from the last frame it really drew, the shot and
  the size, and every pass asks it. Camera, shot and jitter move into the frame packet together (CRU-148). Velocity stays free of jitter,
  as it is today and as a test asserts.
- Particles are added to the picture and may overlap, so a pixel has no one velocity for them. They write a mask of how much they add, and history counts
  less where the mask of this frame or of the last one is set. This replaces the particles in the velocity target that M14.6 left to do here.
- The sky turns with the camera and gets its velocity here.
- Grid, debug lines and gizmo are drawn after the resolve at output size, without jitter, and read the depth as a texture.
- The own player's respawn and a teleport cut the shot.
- A setting in the quality preset, on at floor. Exposure measures the resolved picture (CRU-163), and `ssao_intensity` is applied or goes (CRU-160).

**Out of scope:** sharpening beyond one fixed step; FXAA; vendor libraries.

**Depends on:** M16.5, M16.6, M16.12, M16.13.

**Acceptance:**
- The gate's two items on anti-aliasing, on `reference_ssao`, `greybox` and a scene of thin wires and leaves. The tolerance holds over the covered pixels
  alone, not over the whole picture, and a made-up trail fails the test.
- A particle that crosses the picture leaves no trail one second later, by the same test.
- A cut shows no trace of the old picture in its first frame.
- With the setting off, images are unchanged, byte for byte. If the new place of grid and lines changes the editor's, that goes into a PR before.
- While the camera pans, the ground's texture stays sharp: at least 0.9 structural similarity with the supersampled picture of that frame.

**Verify:** `cargo xtask verify`; `cargo xtask bench`.

### M16.15 Upsampling

**Goal:** a slower card draws fewer pixels and shows nearly the same picture.

**Scope:**
- The resolve writes at output size from a smaller render size: 50 to 100% in each direction, in the preset and in the editor's
  viewport settings. More places of jitter the smaller the scale; textures choose their mip for the output size.
- Render size and output size are two values everywhere. Culling and levels of detail use the output size.
- The floor preset stays at 100%. A second preset, `floor_67`, is measured beside it.

**Out of scope:** changing the scale while the game runs by itself; vendor upscalers.

**Depends on:** M16.14.

**Acceptance:**
- The gate's item on upsampling, on a list of static goldens that the PR names: every one whose scene stands still.
- At 100% the picture is that of M16.14, byte for byte.
- Changing the scale or the window's size, odd sizes included, keeps running without a validation error, in `smoke`.
- A moving object and a turning sky at an odd size and 67% leave no trail, by M16.14's test.

**Verify:** `cargo xtask verify`; `cargo xtask bench`.

### M16.16 The whole gate

**Goal:** M16 is measured.

**Scope:**
- The demo: the path at the floor preset, with captures at six places.
- Every line of the gate, on Linux in the harness and on the owner's RTX 5080: `fly` from the pak, `bench` with `big_world`, `verify --packaged`.
- The old scenes' times before and after, for the owner to accept, and the new baseline.
- What M18.9, M18.10, M19 and M20 build on, in `ARCHITECTURE.md`: the terrain asset, the cook's rules, and what a cell can carry.

**Out of scope:** new features; a line that fails goes back to its task.

**Depends on:** all of the above.

**Acceptance:** the gate.

**Verify:** all commands above.

## M17: Server scale II

**Track:** Server. **Depends on:** M13.

**Goal:** thousands of players in one world, across databases, without the
player noticing a border.

**What it replaces:** one database for the whole world becomes one for each zone, all
from the same module. The collision has been in a table since M17.1. The client's
one connection becomes one to the zone it is in and one to each neighbour it can see
into. Kept as they are: the movement tick, the three rows of a player, the near ring,
and a world of one zone, which works as today.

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
  that meet at the origin. For the eight-zone run each is cut in two. The full zone is not
  the one with the world's spawn point.
- **Held at 250:** at least 250 at every sample. Bots that leave the full zone are
  replaced by others that enter.
- **Crossing:** a committed handoff on foot. Teleports do not count.
- **Active** in a zone is a player whom that zone simulates or lets act. The zones log every
  login, logout and handoff with its time, and the audit computes from that how long somebody was
  active in two. At the end, before the bots leave, every identity is active in exactly one zone
  and has its rows only there. A player who was let go has a `transit` row in the old zone
  (decision 1). **In transit** lasts from that row until the client has the player again or the
  player is offline, on the wall clock.
- **Handoff time** runs from the tick in which the old zone lets go to the first input that the
  new zone applies, or to its `take_over` if the player stands still, both from the servers' rows.
  A handoff that is rolled back is timed in the same way in the old zone. One that is not over
  after 5 s has failed, unless its client had disconnected.
- **Position error at handoff** is the largest correction that the client's prediction gets
  from the moment a zone lets go until a second has passed and every input from before is
  answered, committed or rolled back, for every handoff and not at a percentile. The bots run
  the same prediction.
- **Near radius** is the ring of 3 × 3 cells that the client subscribes to. A player whom a server
  has there and the client does not show counts as stale since they came there. Nobody may be
  missing for longer than 1 s, or be shown twice.
- **Three runs, every bar in each,** as in M13 and void by its rule for a busy machine.
- **A restart of one zone** is a publish of its module with one more column. SpacetimeDB then
  disconnects everybody in that database, and in no other (tried, see below). The whole
  server is also killed (`kill -9`). Both have a run of their own with the same bots; the
  three runs that are measured have no faults in them.

**What was found** and shapes the tasks. How calls between databases behave, tried on 2026-12-28
with SpacetimeDB 2.16.3 and 2.19.0, is in [`KNOWLEDGE.md`](../KNOWLEDGE.md) ▸ Inter-database Call Gotchas
(M17). In our own code:
- The client keeps a login for each module name, so it would be somebody else in every
  zone.
- `NetIndex` and the buffers in `game_client/src/replication.rs` use `(entity_id,
  generation)` and leave out `realm_id`, which the identity contract needs from the second
  realm on.
- After a start the module puts everybody with an open session back on the list of those
  online (`check_online_list`). Input, casts and hits on one target ask for the session, and only
  Nova and bolts ask that list.
- The spawn point is where the four zones meet.

**Decisions:** [ADR 0006](../adr/0006-zone-databases-and-handoff.md). A "decision" by
number below is one of its ten.

**Order:** by number. **Hot paths:** `game_client/` (M17.2, M17.3, M17.5, M17.6), the root
`Cargo.lock` (M17.1) and `tools/xtask`, where `server-gate` and `host` are this track's.
Each task starts with the part others need, in a small PR. M18 moves the
abilities into a table and M17.6 changes how they are cast: whichever comes second adapts.

**Out of scope:** publishing gameplay tables to zones (M18.7); NPCs that cross
a border (after M19); zones that split or merge while they run; trade and parties;
zones on several clusters. **Before a server is public**, and not here: the reducers
for tests that anybody may call, and a limit on the size of a call (M13.3's ledger).

**Done:** M17.1 Collision from a table
([close-out](COMPLETED.md#m171-collision-from-a-table)).

### M17.2 Many zones

**Goal:** the same module runs as one zone or as four, and a client can play in any of them.

**Scope:**
- First [the identity contract](M5-WORLD-IDENTITY-CONTRACT.md): that zones name a player by
  `character_id` (§ 1.3), `realm_id` becomes `zone_id` and is in every key (§ 2.1), who makes an
  account (§ 4.2) and `take_over` (§ 4.5). In § 6 the rule for a module transfer is replaced: a
  handoff gives the player a new `entity_id` under the new zone's `zone_id`, while `generation`
  and `epoch` go on and count for the character. What M5 calls "zone change" becomes "cell
  change", because it stays within one database, and "zone subscription" in § 3 becomes "near-ring
  subscription". `CONTEXT.md` gets **Zone**, **Margin** and **Near ring**.
- A public table `zone`, written only by the owner and the same in every database: number,
  database and its identity, cells, spawn point and neighbours. `zone_id` is that number. A
  row of its own says which one this database is. A reducer meant for a neighbour accepts
  only a sender from this table.
- A public table `border`, written only by the module, with a row for each neighbour: whether the
  border is open, and how many players the neighbour has. It is filled from M17.4 on.
- `cargo xtask host --zones`: reads the zones from the world manifest, publishes a database for
  each and fills its tables. It contacts every zone after a start, because they
  sleep until then. Without `--zones` there is one, as today.
- Accounts by decision 6. Connecting makes none, for a client or a database. Until M17.4 a
  reducer for tests makes a player in any zone, with numbers of that zone's own, and
  the offline players that `server-gate` makes get such numbers too.
- The client keeps one login for each server and world, not for each module name. `NetId` in
  `game_shared`, which has the zone, is the key wherever `entity_id` is one now.
- Spawn points by decision 8. NPCs start around the spawn point of their zone, at
  least 12 m from a border, and stay in it.

**Out of scope:** seeing or crossing a border.

**Depends on:** M17.1.

**Acceptance:**
- Live tests: a player in each of four zones, with the same identity rules as in one; looking into a
  zone makes no account; a client that calls a reducer for neighbours is refused.
- A login from before this task is still used after it.
- A zone of four holds exactly its cells and their margin.
- After `kill -9` and a start with `host --zones`, all four zones tick without a client.
- With one zone, the live tests and uniform-250 are unchanged.

**Verify:** `cargo xtask host --zones`; live tests; `cargo xtask server-gate uniform-250`.

### M17.3 Seeing across a seam

**Goal:** a player near a border sees the other side as if there were none.

**Scope:**
- `SpacetimeNetClient` holds a connection to the zone it plays in and one to each zone
  that has collision for a cell of its near ring, closed 64 m after. It asks for cells by
  decision 5. The connections to neighbours only read: login, session, scene and
  prediction belong to the first one.
- Each connection has its own clock offset, used for everything that comes from it.
- `cargo xtask server-gate` starts several zones and reports ticks and pings for each.
  `net_bots` measures the age of players on the other side, and who is missing or there twice.

**Out of scope:** crossing.

**Depends on:** M17.2.

**Acceptance:**
- Live test: two players 10 m apart on two sides of a seam, and one in each zone at the corner
  where four meet, see each other, with the right position, hp and death. So do two who have the
  same `entity_id` in their zones, and one who stands 2 m outside their own zone, seen by
  a client that logs in 120 m from the border.
- Pacing along a border opens and closes no connection.
- A neighbour that goes away or refuses the login takes its players with it; the client plays
  on in its own zone, and they come back with the neighbour.
- 250 bots within one near radius of a seam: age of the others p95 at most 250 ms.
- **A first look at the gate's load:** 500 bots near the seams of four zones, without a handoff,
  but walking, so that connections open and close. Late inputs at most 1%, cores and memory of
  bots and server recorded. In M13, 500 bots took 3 to 6.4 cores with one connection each; here it
  is up to four. If they are late, all connections of a process share one runtime. If that is not
  enough, the owner decides about a second computer for the bots.

**Verify:** live tests; `cargo xtask server-gate` with the new scenario; two clients on
two sides, by script.

### M17.4 Handoff on the server

**Goal:** no crash and no publish loses a player or doubles one.

**Scope:**
- `transit`, `admit_player`, its outbox and its result, `take_over`, `admitted` and `moved_to`, by
  decisions 1 to 6. What travels: identity, `character_id`, `generation`, name, motion state, hp,
  mana, global and other cooldowns, `epoch`, the last applied input, and how many times the player
  was handed over. It travels as one value with a version, so that a later field (an inventory)
  does not change the outbox table. A cast ends with the handoff. The dead are not handed over.
- `dev_teleport` into another zone is a handoff too. That is how bots get to their zones.
- `transit` and `moved_to` are public, and a client subscribes to its own rows, as with
  `own_player`. So the transfer id is no secret, and knowing it allows nothing.
- `take_over` needs the transfer id and the `epoch`, and works once, only for the login that the
  transfer is for. One that comes before the player is there changes nothing. Whoever logged in
  since then keeps the player.
- The wall of decision 3 in the shared movement code, on the server.
- The limit of players in a zone is a setting, 250 by default. A login or a handoff to a full zone
  is refused; a rollback never is. Whoever lost the connection less than a minute ago keeps their
  place.
- A private log in both zones: id, player, both zones, what happened, and when; logins and logouts
  too. Rows are removed an hour after a transfer ended, counted in ticks so that a server that is
  down does not age them, and the audit joins the logs of all zones.
- Test clients that cross, without the game client.

**Out of scope:** the game client; what others see.

**Depends on:** M17.3.

**Acceptance:**
- Live tests: cross and come back with every field compared; A to B to A, also while A has not yet
  got its result; a login with an old memory of where the player was, and one in the zone they
  were handed to; the corner; a full zone; a client that leaves in transit, and one that cannot
  connect to the neighbour; two logins at once, through two zones, make one player; a second login
  during a handoff.
- Live test of a result reducer that fails, after an admission and after a refusal: decision 2
  ends both rightly.
- **Faults with 50 handoffs under way:** the old zone published anew, the new zone published anew,
  each with and without disconnecting, and 20 kills of the server at different moments. The logs
  must show that both a call not yet run and a result not yet back were hit. Each transfer ends as
  one of the two, and no player is missing or there twice.
- Players return after a restart where the zone's rows had them, before they move.
- 50 players who cross to one zone in the same tick: handoff p95 at most 500 ms.
- In transit for at most 5 s, with the time in which the server is down. If its start alone
  takes longer, that number goes to the owner.

**Verify:** live tests; a `seams` scenario of `cargo xtask server-gate`, with and without faults.

### M17.5 Handoff in the client

**Goal:** a player crosses a border and notices nothing.

**Scope:**
- The client keeps its inputs over a handoff and sends those without an answer to the zone that
  has the player afterwards, the new or the old one. Answers of the zone it left are ignored.
- The prediction stops at the wall of decision 3 as well.
- Others see one player who walks on: the client knows them by `character_id`, also in the far
  ring, and shows the row that was handed over more often.
- At login the client follows `moved_to`, waits while the player is in transit, and says so when a
  zone is full.

**Out of scope:** hits across a seam.

**Depends on:** M17.4.

**Acceptance:**
- Position error at most 0.5 m in the bots' handoffs, and in tests that cross at a sprint, in a
  jump, while stopping, and with 400 to 500 ms of delay.
- An observer's proxy of a crossing player is neither removed nor made anew, whichever zone's
  change arrives first, and when the player stops within the strip.
- A player walks against a full zone's border for 10 s without corrections over 0.5 m, and is let
  in when there is room.

**Verify:** live tests; the `seams` scenario; a recording of two clients.

### M17.6 Fighting across a seam

**Goal:** a border protects nobody.

**Scope:**
- A player as a target is named by `character_id` and `generation`, an NPC by zone and
  `entity_id`, in the client, the HUD and the reducer. If the target left during the cast, the
  attack follows `moved_to`.
- **Strike and Nova:** by decision 9. The target's zone checks what it has (alive, range, and
  sight for Strike), by the same code as for its own players.
- **Firebolt:** the target's zone aims, because it knows where the target is, and starts the bolt.
  A bolt that comes near a border flies in both zones; each tests its own players, and the
  first hit ends it in both. An observer sees one bolt.
- One call per tick and neighbour carries all attacks of that tick.

**Out of scope:** new abilities; anything that heals or helps others.

**Depends on:** M17.5.

**Acceptance:**
- Live tests: each ability across a seam hits, and is refused out of range and on a dead target,
  Strike and Firebolt also behind a wall. A Firebolt at a player who crosses during the cast or
  the flight, or whose caster crosses during the flight, hits or misses as in one zone, at the
  corner too. A caster who crosses during the cast loses it.
- Nobody is hit twice by one attack, tested with players who cross while a Nova is under way.
- Killing across a seam: the victim respawns, and both sides see one death. An attack that arrives
  after the respawn does nothing.
- 100 bots who fight over a seam: hits land in both directions, with at most one such call per
  tick and neighbour, and both zones hold the uniform bars.

**Verify:** live tests; `cargo xtask server-gate` with the new scenario.

### M17.7 The gate

**Goal:** the numbers, and the slice to play.

**Scope:**
- The scenario `zones-500` in `cargo xtask server-gate` with the audit and the bars above, three
  runs. Before the warm-up the bots log in at the spawn point, a few at a time,
  and teleport to their zones. The full zone's limit is set to 260.
- The two restarts, each in a run of its own. There every bot is back within 30 s where its zone's
  rows had it, the audit holds, and with one zone restarted the others hold their bars.
- M13's gate once more: three runs, and its long one.
- `zones-1000` on eight zones, recorded.
- The packaged client on the owner's PC against four zones and 100 bots on the agent machine,
  as a script and a recording.
- What the owner needs to choose a host: cores, memory and traffic for each zone as far as they
  can be told apart, what the server must allow (all zones on one server or cluster), and the
  prices of three offers.

**Depends on:** M17.6.

**Acceptance:** every line of the gate, with its number, in the close-out.

**Verify:** `cargo xtask server-gate --runs 3 zones-500`; `cargo xtask server-gate --runs 3
--soak`; the recording.

---

## M18: Editor data model

**Track:** Editor/Data. **Depends on:** M12; the brushes also on M16.10. Carries old Tasks 52 and 54, and
the runtime fix from old Task 45. Editor work follows [`docs/EDITOR-UX.md`](../EDITOR-UX.md).

**Goal:** the editor is driven by data it can describe: components by a schema, prefabs by what differs, game data by
typed tables.

**What it replaces:** five hand-written lists of components become one description for each. 73 places that change the
scene without undo go through one. A prefab that is a copy of one entity becomes a linked tree. The abilities' numbers leave
the code. Kept as they are: hecs, the names in the scene file, the docking, and the graph documents.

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
- No entity, component, field or value in a scene, prefab or table file is lost by opening and saving it, also where this build does not know it.

**What the gate's words mean:**
- **Registered component:** each one that the scene file can hold, those of `game_shared` and of plugins included, Transform and Player too.
  Name, id and parent belong to the entity and are not components; they have tests of their own. The tests go
  through the registry, whose list is compared with the types that the scene file knew before, and none is left out by what the Inspector shows. One without fields has nothing to edit, so only add and remove count. Removing one that another needs removes both, as one entry.
- **Identical bytes:** the text that a save of the whole scene would write, order included. For heights and weights, the files.
- **One undo entry** also covers what a change brings along: a point light on an entity without a Transform adds both. A drag or
  a typed number is one entry, and one that ends where it began is none, unless it begins or ends an override.
- **Updates 100 instances:** in the scene that is open, in a parked tab, and in a scene that was closed. Each instance has another override, some saved and some not, and one of them the value
  that the base gets. The 100 are of the outermost of three prefabs, and the innermost changes.
- **Lays out only the visible rows:** exactly the rows that cross the body of the grid, by their keys, at the top, in the middle, at the end, and with a row half in view.
- **Lossless:** the file that the editor wrote is the same, byte for byte, after export and import into an empty table, order of rows included. A table that holds something a CSV cannot, such as an unknown field, is neither exported nor imported into, and the editor says why.
- **Needs no module republish:** nothing publishes the module, its hash in the database stays, and the clients stay connected.
- **Matches its golden heightfield:** the bytes of the sector files, on Linux and Windows.
- **The surfaces it touches:** Details, content browser, outliner, viewport, document tabs, prefab composition, data assets and tables, landscape tools,
  command palette, in-editor documentation. A task that changes another one brings its golden too.
- **Lost:** comments and spacing in a file are not values. Inside what is unknown they are kept as well.

**What was found in the code** and shapes the tasks (checked 2026-12-29 at cef4f0bb):
- **Saving can drop entities.** It writes the roots in the Hierarchy panel's own list, and syncs that list only when the
  panel is drawn or after undo. An entity without any component is not written, and its children lose their parent. A child whose parent is not found is loaded but never saved.
- **Undo can miss.** Commands hold hecs handles. Undoing a delete makes new ones, so older entries change nothing and report success.
  Stop clears the history, which holds 100 entries.
- **Loading changes the scene:** `asset_resolve` replaces a mesh's list of materials when the model has another number of slots.
- Duplicate copies only the name and the Transform. Paste copies all, but not the target of an `OrbitCamera`.
- Two entities with one id: a graph's reference to it leads to neither, a child or an `OrbitCamera` takes the first. A parent that is not found is looked up by name, and a camera falls back to the first character. An entity without one gets another at each load, as in `demo.scene`.
- A scene opened in a tab lacks the node registry, the caches for graph plans and curves, the game's commands, Claw's runtime and the project's gravity. Without the registry graphs do not compile, so the three
  resources that the outline named would not have been enough. A changed graph or curve does not reach a parked scene.
- The scene's version is written and never read. An unknown component stops the load; an unknown field is dropped at the next save.
- Seven types in the scene file have hand-written readers, because RON loses the names of choices inside tagged data. `ron::Value` loses them too.
- A change to a rigid body or collider needs its handles rebuilt; a changed parent does not mark the child as moved.
  Bodies and simple colliders of a child stand at its local place, as if it had no parent.
- A prefab has one entity. The editor cannot make, open or drop one. The only file is `graph_cube.prefab`.
- `cargo xtask verify` refuses a scenario that writes under `content/`, so the demo needs a project of its own.
- The snapping bar and Eject exist. Preferences lack only an interval for saving by itself.
- Left drag in the viewport turns the camera, and a golden holds that.
- The table widget draws only visible rows. It names an open cell by its place, so sorting moves the edit to another row.
- Three places on the server read an ability, none in every tick. The game without a server has no abilities. The client predicts
  movement only.
- The schema alone does not strip `physics_rapier` from exports, as the outline said: the physics types are used in ten
  files, and the crate has no feature.

**Decisions:** [ADR 0008](../adr/0008-component-schema-prefab-links-and-tables.md). A "decision" by number below is one of its.

**Order:** M18.1, M18.2, M18.3. After that four strands may run side by side: M18.4 and M18.5, the prefabs; M18.6 to M18.8, the tables, of which M18.6 and M18.7 do not wait for
M18.3; M18.9 and M18.10, the ground, once M16.10 is there; M18.11 and M18.12, the editor, M18.11 better after M18.5, since both change the outliner. M18.13 comes last.
One agent takes them by number and skips the ground until its blocker is done. Where two tasks, here or in M16 and M17, may land in either order, the later one adapts and tests what they share. M21 needs M18.2, and its `[Edit]` fields M18.3.

**Hot paths:** `engine/src/engine/{plugins,physics,scripting}` and `game_client/` (M18.1 to M18.4), the ECS API (M18.1),
`game_shared` and `crates/{schema,schema_macros}` (M18.2, M18.6, M18.7), both `Cargo.lock` files (M18.2, M18.8), `game_client_net` and `server/` (M18.7, reviewed by the Server track), `crates/cook`
(M18.4, M18.6, M18.9), the terrain runtime and shaders (M18.9, M18.10, both reviewed by the Render/World track). Each goes first, in a small PR.

**Out of scope of the milestone:** gameplay tags, until something reads them; stripping Rapier from exports; the gizmo of our own (CRU-98); placing
props by hand; moving and renaming assets with their references; several people in one scene; new gameplay, such as abilities offline.

### M18.1 A scene that keeps what is in it

**Goal:** every tab runs the whole game, a save writes everything, and undo changes what it names.

**Scope:** (decision 7; two PRs)

*First, worlds:*
- One function makes a world, for the start, a tab, a new scene and the standalone game. Plugins that are on hand in how to make their
  resources, not the resources. The node registry is shared, and gravity and time step come from the project, also in the package.
- A scene that comes back to the front takes over every graph, curve and script that changed meanwhile, also one that did not compile before.
- The windowed editor obeys `--scene` (CRU-138).
- **Scenarios that write:** one may ask for a copy of the project in `target/`, and names the files it expects afterwards. `content/` stays guarded.

*Second, ids, order and commands:*
- Every entity of a scene has an id. A missing one is computed from the scene's path as `asset_source` names it (relative to `content/`, with `/`) and the place in the file, so every program finds the same; `demo.scene` gets its ids written.
  Of two entities with the same id the first in the file keeps it, as children and cameras find it today, and the other gets another, with a message. A reference by an id that nobody has leads nowhere, for graphs, parents and cameras alike, and is written back;
  a name finds a parent only where an old file has no id and one entity has that name. A circle of parents is refused before the open scene is replaced.
- The scene's document holds the order of the roots. A save writes every entity once, also one without components. One whose parent is missing is shown as a root, marked, and written back with its old parent.
- A command works on the document and holds ids. One that fails changes nothing, says so in the console, and leaves both stacks as they were.
- Add, add child, rename, reparent, reorder, delete and duplicate are commands. Undoing a delete puts the entity back in its place, among its
  siblings too, and selects it (CRU-61). Duplicate is copy and paste (CRU-46), and what is new is selected (CRU-67).
  Every reference inside a copy points to the copy, that of an `OrbitCamera` too. A new parent marks the child as moved (CRU-161).
- "Unsaved" compares the number of the state with that of the last saved one. Each new state gets a number that was never used, and undo and redo go back to the number of the state they restore. A direct write of the Inspector, until M18.3,
  gives every state in the history a new number, so none counts as saved, and voids the redo steps.
- The history outlives Play and Stop, and nothing done while playing enters it. When Stop fails, the scene from before Play is kept, and no other tab can come to the front before it is back. Selection and open rows are kept by id.
- Apart from the Inspector until M18.3, only a command changes a saved field while editing. What a model says about its materials is used when the list is empty, and not written into it.
- Scene shortcuts come from the key map (CRU-44) and reach the scene only while its tab has the focus. The version of a scene and prefab file becomes a whole number, and "1.0" reads as 1. It is read before the rest, and a newer file is refused with a message and left as it is.

**Out of scope:** undo in the Inspector (M18.3); two scenes that run at once.

**Depends on:** nothing.

**Acceptance:**
- Test: `runner_demo.graph` runs in a scene opened in a second tab, and in one parked while its graph or curve changed; with Claw also `claw_door.scene` and its script. Without Claw that scene keeps its data.
- Test: the start, a tab and a new scene have the same resources, by the list of the worlds themselves; the standalone game has all but those that a list in the test names, each with its reason, and gravity and time step of a project that changed both. A plugin that is off adds none.
- Test: move, delete, undo, undo: the entity is where it was before the move. 200 random edits of all kinds with a history of 250, all undone, then all redone: the
  same bytes at both ends, also with Play and Stop in between.
- Test with a history of 5: save, edit past the limit, undo as far as it goes: the scene is unsaved. So it is after save, undo, another edit, and after save, a direct write, undo; after save, undo, redo it is saved.
- Test: a root that no panel has seen, an empty entity with children, and a child without its parent are in the saved file, in their order. The child does not go to another entity of the same name, nor a camera to another character.
- Test: of two entities with one id, a child and a camera still belong to the first after two saves. A scene without ids gets the same ones from the project, from a copy of it in another folder, and from a pak.
- Test: files one version above what this build writes, by its constant, and of version 10 are refused and unchanged on disk; "1.0" and 1 load.
- Test: a Stop that fails loses nothing, and works once its cause is gone.
- Test: a mesh with two materials whose model now has three slots keeps the two.
- Each committed scene, loaded and saved, then loaded and saved again, gives the same file both times, with the entities of the first.

**Verify:** `cargo test`, also with `editor` and with `claw`; `cargo xtask verify`; `cargo xtask smoke`.

### M18.2 Component schema

**Goal:** a component is described once, and everything that reads or writes it uses that. (Old Task 54-A, first half.)

**Scope:** (decisions 1 to 6; two PRs)

*First, beside the old code:*
- `crates/schema` with the description and the value, and `crates/schema_macros` with `#[derive(Schema)]`. Kinds: yes/no, whole
  numbers with width and sign, decimal numbers, text, vectors, colour, rotation, angle, choice whose cases have fields, list, map by name, nested struct, and references to an entity, also "one that has this component",
  and to an asset of a kind. Any kind can be marked "may be missing".
- The registry in the engine. `game_shared` has one list of its components, and plugins describe theirs, apart from switching themselves on.
- Tests that compare it with the old code for each component.

*Second, everything moves over:*
- Saving, loading, copy and paste, undo of a delete, Play and prefabs. `ComponentData`, both hand-written directions, the
  match in `prefab.rs`, the seven readers and the presence bits go. References are found by their kind.
- Fields that are not saved say so. Old spellings that the readers accept today (`mesh_index`, `material_path`, a shape without a type) become former keys or one small upgrade step each; `shadow_bias` stays ignored.
- Unknown components and fields are kept (decision 5). A file with the same component twice in an entity is refused with its name.
- The `add-component` skill is rewritten, and `ARCHITECTURE.md` says how M21 uses the schema.

**Out of scope:** how the Inspector looks; `[Edit]` in Claw (M21).

**Depends on:** M18.1.

**Acceptance:**
- Test, over the registry: each component with random values in every field and each case of each choice is the same after value → RON → value, and after copy,
  delete and undo, and Play and Stop.
- Test: files with each field left out, and with each old spelling, load as the old code loaded them. The expected values were written by the old code before it went.
- Each committed scene and prefab loads to the same world as before the change.
  Saved again, the files differ from what the old code writes only where the PR lists it.
- Test: a scene with an unknown component, an unknown field in a known one, and a component of a plugin that is off, with an unknown choice in a known field, a number outside its limits, bare names, choices with fields, a whole number above 2^53, text with escapes and a comment, keeps all of it through load, an edit in the same
  component, copy, undo of a delete, Play and Stop, and two saves.
- Test, shaped like the reload of a script: a description made while the program runs, with a default and a reference to an entity, is saved and loaded. Then it changes: one field is gone, one is new, one has another
  type. Values that fit stay, the new field has its default, the others are kept and come back with the field. Paste gives the reference its new id.
- Test: reading each field by the description's type and the registry's offset gives the registry's value.
- The gate checks `schema` for wasm32, and that `cargo tree -p schema` shows neither the engine nor hecs.
- Reading `greybox.scene` into a world, without assets, takes at most 1.5 times as long as before: release build, median of 100. The PR gives the build time of `rust_engine` before and after.

**Verify:** `cargo test`; `cargo xtask verify`: no golden changes.

### M18.3 Inspector and undo from the schema

**Goal:** every value can be edited, undone and explained, without code for each component. (Old Task 54-A, second half.)

**Scope:** (decision 7; three PRs)

*First:* one pick list and one kind of row for everything (CRU-194). Rows take a description and a value and give back an edit: path, before, after. They know no scene, so M18.8 draws a table's row with them and its own undo.

*Second, the new Inspector:*
- The Inspector draws rows from the description. What needs a shape of its own registers one for a kind or a component: rotation in degrees,
  asset slots, collider shape, particle modules, the sky. These change values through the same function as plain rows. The variables of a graph become a description made while the program runs (decision 2).
- One command for edit, add and remove, with a label such as "Set Speed of Door". What the registry says about a change also happens on undo: a body leaves the physics world before
  its component goes, and comes back with it. A drag shows at once and is one entry when it ends. Limits apply to an edit, never to drawing.
- An open edit is finished or dropped before Play, a save, another selection, another tab, a reload and closing.

*Third:*
- Panels, also those of plugins, get a view of the scene that cannot write, with a function to edit. So the compiler finds a panel that goes past undo.
- Several selected entities: shared values, "mixed" where they differ, and an edit goes to all of them as one entry, or to none (CRU-51).
- Add Component is the searchable list by category, with what this entity cannot get now last, and why (CRU-72).
- Rows fit from 260 px on (CRU-41, CRU-53, CRU-54, CRU-79). While playing, values are shown and locked (CRU-68). A changed value has the
  arrow back to its default. Doc comments are the tooltips.

**Out of scope:** new widgets for sound and particles; editing while playing.

**Depends on:** M18.2.

**Acceptance:**
- Test, over the registry: for each field one edit through the Inspector, for each component one add and one remove, is one entry; undo gives the bytes from
  before, redo those from after.
- Test: a component added to `game_shared` in the test build shows in Add Component, is edited and saved. No file of the editor names it.
- Test: after edit, remove, undo and redo of a body, a collider and their parent, the physics world has the same bodies at the same places as one built from the scene, with physics on and off.
- Test: 120 frames of the editor with each component selected in turn change no byte of the scene.
- A lint in the gate finds writes to the edited scene in `engine/src/engine/{editor,plugins}` and `game_client/src` outside a command.
- Test: the rows edit a value that is in no scene.
- Goldens: a filtered Inspector, a changed value with its arrow, Add Component open, mixed values, 260 px wide, while playing.

**Verify:** `cargo xtask verify`; `bash scripts/lint_design.sh`.

### M18.4 Prefabs that stay linked

**Goal:** a scene holds a link to a prefab and what is different about this one. (Old Task 52.)

**Scope:** (decisions 8 to 14, with the table of actions and the example of a file; three PRs)

*First, bodies of children:* bodies and colliders of a child stand where it stands in the world, in physics and in the cook, and what physics moves is written back as a local place, parents first, against the parent's place in the same step.
  The place of a dynamic body in the world belongs to physics alone: a parent that moves does not move it.

*Second, links are read:*
- A prefab file holds a tree, each entity with an id. The scene file and the prefab file can hold links with overrides. Such files have version 2. `graph_cube.prefab` is moved over.
- One function resolves links into plain entities, also inside each other. A circle is refused by the command that would close it, when saving and when loading, with the names of its files. It is used by
  loading, Spawn Prefab, the editor, the collision cook and `crates/cook`; `Prefab::instantiate` goes. Computed ids do not come from the sequence that threads share (CRU-184).
- Spawning registers the bodies of the whole tree. Each spawn has ids of its own.
- The collision cook lists the prefabs among its inputs.

*Third, they are edited:*
- One function finds the overrides (decision 9). When a prefab file changes, instances in open and parked scenes are built again and keep theirs, with selection, open rows and history.
- In the editor a missing prefab leaves a marked entity that keeps link and overrides; a cook fails and names it. An override without a target is kept in the instance's list. What the table of actions refuses is refused by the command.

**Out of scope:** the editor's surfaces (M18.5); links for things already placed; prefabs over the network.

**Depends on:** M18.3, and M16.1 for the package. Until M16.3 the packaged game resolves links when it loads.

**Acceptance:**
- Three levels deep, with an override at each level on the same field: the outermost wins; taken away one by one, the next one shows. The same prefab placed twice in one keeps two sets of overrides.
- The gate's 100 instances, one also with an added and one with a removed child: after the base changed, each has the new values and its own. The base then changes a second time: the override that had met its value still holds, before and after a save. Reverted while equal, it follows again; undo brings it back, still equal. No change of the base adds an override. A value written past the commands just before the change is an override afterwards.
- A list changed in an instance stays as it is when the base puts an element in front; reverted, the base's list shows.
- One prefab with every registered component at random values, an unknown one and one of a plugin that is off, placed once: load, 120 frames in the editor, Play, Stop, park, come back, save: no override, the same bytes. The next `f32` after a value is an override, the value itself typed again is none.
- The prefab's file changes and the scene is saved in the same frame: the scene's file is as before, and opened again it has the new values.
- An edit on an instance, then a change of another field of that component in the base, then undo: no override is left. The same with a removed component, a deleted child, and the same field: undo gives the base's new value. After the prefab lost the part, undo takes the unused override away, and the step before it is undone too.
- A graph value in the scene and one inside the prefab name the right entity in each of two instances, after save, load, duplicate, and after the base got another entity in front.
- The prefab is missing, lost a field, or lost an entity that an instance changed, gave a child, and that the scene refers to: the saved file is the loaded one, twice, the child is in the outliner, and with the entity back all is as before.
- The base's collider becomes a ball while the instance has another radius for its capsule: unused, and back with the capsule. The base gets a light where the instance had added one: the instance's stays, and reverted the base's shows.
- A variant of a variant: its base's entities have the same ids in the scene, after save and load, in a pak, and after Unlink.
- Edit a part, take the prefab's file away, undo, redo, put it back: the value of the redo shows, and the steps before can be undone.
- An edit on an instance whose prefab is missing is refused, but its place, a Revert and a child added to it can change, and are saved.
- A prefab dropped into itself, or into one that it contains, is refused. A file with a circle does not load and stays as it is.
- Unlinked, a variant with an instance inside keeps every value, id and reference.
- Test: a body in a child, in an instance that is moved and turned, is hit where it is drawn, by physics and by the server's collision; one that falls, and one under a parent that moves, are where physics has them after a second, and so is that of a second copy from a graph. A changed collider in a prefab marks the scene's collision as out of date.
- `verify --packaged` passes with a scene that has instances, whose entities have the editor's ids.

**Verify:** `cargo test`; `cargo xtask verify`; `cargo xtask verify --packaged`.

### M18.5 Editing prefabs

**Goal:** a prefab is made, placed, changed and given back without leaving the editor.

**Scope:**
- **Make and place.** Create Prefab from an entity with its children leaves an instance in its place. References in the scene to what was selected are changed to the new ids in the same undo step; those from the selection to outside stay on the instance. Undo leaves the new file. New Variant. Dropping a prefab into the
  viewport or the outliner places it under the pointer (CRU-31, prefabs only).
- **Open.** A prefab opens in its own tab, by a double click or from an instance, under a light and a sky that belong to the tab and are not saved.
- **Select.** A click takes the outermost instance; a click on what is selected goes one level in.
- **See.** In the outliner instances start closed, and badges mark an instance, one with overrides, an added part and a missing prefab. Details marks an override, also one that has the prefab's value. On a part of an instance the arrow means the prefab's value, and is the only one.
  The root of an instance lists all its overrides, also what was removed and what is unused, each with its Revert. The link is an asset slot there, so a renamed prefab can be found again.
- **Give back.** Apply writes changed values and added or removed components into the prefab that the instance links to, for one or all. What names an entity that the prefab does not have, such as one of the scene or one added to the instance, is refused, with the reason, and stays an override.
  The prefab's tab opens behind the scene's and is unsaved, and Apply is a step in its history. Until it is saved the instance keeps its override, marked "Applied. Save barrel.prefab to update the others."
  When the prefab is saved, the override ends if the file and the instance both have the applied value: a step in the scene's history, so the scene is unsaved. If they differ, it stays and waits no longer; after a save that failed it still waits. A scene that was closed meanwhile keeps it, as an ordinary one.
- Save All saves prefabs before scenes, and closing asks again what is unsaved after it. Unlink is there too.
- The outliner's context menu gets what is missing (CRU-73). Renaming or deleting a prefab says how many scenes use it.

**Out of scope:** Apply for entities, which are pasted into the prefab's tab; Apply to a prefab deeper inside, which is done in its own tab; pictures of prefabs in the browser; dropping models and materials.

**Depends on:** M18.4.

**Acceptance:**
- A replay makes a prefab, places three, changes a field on one, applies it, undoes that in the prefab's tab, applies again, saves the prefab, then the scene; both files match the expected ones, the scene's without an override, and all three show the value.
- Apply, then either undo it in the prefab's tab or change the instance again. After the prefab's next save the instance keeps its value and its override. After Apply, Save All and closing, the scene opens without one. After Apply and the prefab's save, two undos and two redos in the scene end without one.
- Apply, save the scene, close the prefab without saving, open the scene: the value is there.
- Apply all on an instance with a graph value that names an entity of the scene, and one that names a child added to it: both stay overrides and still name them.
- A click on a child's mesh takes the root, a second one the child. A renamed prefab is found again through the link's slot.
- A graph value outside the selection that named a selected child names it after Create Prefab, after undo and redo, and after save and load.
- Create, place, revert and unlink are one undo step each, by the test of 200 random edits, now with prefabs and the table of actions in it.
- Goldens: an instance with overrides and their list, an unused one in it, a prefab in its own tab, three levels in the outliner, a missing prefab.

**Verify:** `cargo xtask verify`.

### M18.6 Tables as data

**Goal:** the game reads its numbers from a file that everybody can check.

**Scope:** (decision 15)
- `.table` files: which table, its version, and rows by key, in a form that only one writer makes. Row types are Rust structs in `game_shared` with the same derive and flat fields, a list of them as for
  components, former names, and a check for each row and for the whole table.
- Reading, checking and writing without the editor. A file with a mistake is refused with row and column. Unknown fields are kept (decision 5).
- One hash over the checked values, sorted by key, with the names of table and fields and each number by its bits. It is the same on Linux, Windows and wasm32, for RON and the cooked form.
- The cook packs tables; the game reads them through `asset_source`.

**Out of scope:** the grid (M18.8); rows that refer to rows, lists and nested values in a row, until a table needs them; graph nodes that read a row (M19).

**Depends on:** M18.2, and M16.1 for the package.

**Acceptance:**
- A bad file for each kind of mistake (double key, double field, wrong type, out of range, missing value, newer version, cut off) gives an error with its place, never a panic.
- One pinned hash on Linux and Windows, also after the rows of the file were put in another order. Another number, name or key gives another hash.
- A row with an unknown field, edited in another field, keeps it through two saves.
- The client without networking reads a table of a test project from a pak in a directory without a checkout.

**Verify:** `cargo test`; `cargo xtask verify --packaged`.

### M18.7 Abilities from a table

**Goal:** a cooldown changes while people play.

**Scope:** (decisions 16 and 17; the Server track reviews it; two PRs, the database first)
- `content/data/abilities.table` holds the numbers, names, key slots and types of the four abilities. What a type does stays in the module. One check in `game_shared` holds the type of each id and says which
  numbers a type allows and that no two share a key; the file's reader, the publisher and the server call it.
- A public table and a reducer that only the database's owner may call: check, compare the hash, replace, all in one transaction. The three places on the server read the row. Nobody enters a world without abilities, as without collision.
- `cargo xtask publish-data`, locally and to a named server, sends the saved file and never the module. After an answer that did not arrive it reads the hash back. `host`, `server/publish.ps1`, `collision-check`, the server gate and the bots use it too. One read of the file serves all zones. With zones it goes through all, says
  how each ended, fails if one failed, and may be run again.
- Client and HUD read the rows that they subscribe to, as one complete set. A key whose ability is gone does nothing. A running cooldown has its start and its end from the server, also after joining again and after a handoff (M17.4); nothing works its end out from the table. Without a server the game reads the file.
- The wire version goes up. A database of the older version is refused before the module is published, by `publish.ps1` too; nothing deletes one by itself.

**Out of scope:** movement numbers, which client and server must change in the same step; casting offline; rights finer than owner; the button in the editor (M18.8).

**Depends on:** M18.6.

**Acceptance:** (against a local database made for the test)
- Publishing Nova's cooldown as 3 s: the module's hash stays, two connected clients see the new number, and the next cast can be repeated after 3 s and not before.
- Publishing twice writes nothing the second time. A stranger, and a row for each way that the check refuses, leave the old rows.
- A cast under way, a bolt in the air and a running cooldown end as decision 17 says, on the HUD too, also when the cooldown becomes 0 and when the ability is taken away. An id published with another type is refused, also after it was gone.
- Its answer lost after the change was made: publishing reads the hash back and writes nothing more.
- The module computes the pinned hash of M18.6 itself.
- Two zones, one of them not there yet: publishing names it and fails; run again when it is, both have the same hash.
- Two running zones with different rows: a bolt that crosses, and a publish before it hits, give the numbers of its first zone in both. Whichever of this and M17.2, M17.4, M17.6 lands second takes over its half.
- The client without networking shows a changed `abilities.table` from a pak.
- `server-gate` stays within its limits.

**Verify:** `cargo xtask server-gate`; `cargo xtask collision-check`; the live tests of `game_client_net`. CI has no SpacetimeDB, so the PR says where they ran.

### M18.8 The table editor

**Goal:** game data is edited in a grid, by people who do not write Rust.

**Scope:**
- An asset tab: the grid above the selected row's details, as M18.3 draws them. Add, copy and delete rows, sort and filter without changing the file. A key is given once and never changed. An open cell belongs to a row's key and a field, so
  sorting cannot move it. Undo as in the curve editor.
- A table that changed on disk while it is open is never replaced under unsaved work or an open cell; the editor asks.
- CSV out and in, in the file's order whatever the grid shows: a header with the field names, text in quotes, empty and missing told apart. An import is checked as a whole, shows what is wrong and which rows would go, changes nothing if something is wrong, and is one undo step. The `csv` crate, in the editor and tools only.
- A row type can be marked as a data asset: its file has exactly one row and opens without the grid.
- Publish Data, for the saved abilities and the local database only, with its result in the console.

**Out of scope:** formulas; copying blocks of cells, which CSV covers.

**Depends on:** M18.3, M18.6; the button on M18.7.

**Acceptance:**
- The gate's points on the grid and CSV. Text with commas, quotes and line breaks, and random `f32` values, -0.0 too, come back the same.
- A replay sorts while a cell is open, and the edit lands in its row; so it does after filtering and after scrolling it out of view.
- Each mistake that a CSV can hold leaves the table as it was, and so does a good one for a table with an unknown field. A shorter file names the rows that would go.
- Goldens: the grid with a row's details; 10,000 rows, scrolled to the middle; a data asset.

**Verify:** `cargo test`; `cargo xtask verify`.

### M18.9 Sculpting

**Goal:** hills are made with the mouse.

**Scope:** (the Render/World track reviews it)
- A Landscape mode in the viewport: raise, lower, smooth, flatten; size, falloff and strength, by the panel and by keys. A circle on the ground shows the brush.
- A stroke is a list of places on the ground, a fixed distance apart and rounded to 1 cm, each found on the ground as it was when the button went down. So it does not depend on the frame rate. It uses no `sin` or `powf` of the system.
- Changed heights belong to the scene's document, not to the loaded cells. They survive flying away, another tab, Play and Stop, and count as unsaved. A height on an edge changes in every sector that has it. Only one open scene may change a world.
- While the button is down the cells follow. When it is released, so do their levels and errors, the neighbours whose normals changed, the coarse mesh of each touched sector, and the skirts around it.
- One stroke is one undo step that holds the old and new values of the touched heights. A save writes new files, then one list of them with a hash for each, which gets its name only when it is whole, then puts them in place. The next start finishes a whole list whose files are whole or in place already, and drops anything else.
- Collision is cooked again at a save, for the touched cells only. Play in the editor collides with the changed heights at once; Play As Listen Server asks to save first.
- The generator refuses to write over a sculpted world unless `--force` is given.

**Out of scope:** erosion, stamps, holes, roads; making a world larger.

**Depends on:** M18.3 and M16.10.

**Acceptance:**
- The gate's point, with a stroke given by its places, over a corner of four sectors, and one in the negative half of the world. A replay with the mouse proves the picture.
- After a stroke, and after its undo, meshes, errors and skirts are those of a fresh load.
- Exactly the cells that hold a changed height are cooked, by the list that the cook prints.
- Sculpt, fly 1 km away, switch tabs, play, stop, save: the file has the stroke, and in Play the player stands on it.
- Stopped at each step of a save: the world opens with all of the old or all of the new heights, and edges match.
- On the 8 km world a brush of 50 m keeps the main thread under 8 ms at p99, by the profiler (owner's PC).
- Goldens: the mode with its circle and panel, before and after a stroke.

**Verify:** `cargo xtask verify`.

### M18.10 Painting the ground

**Goal:** grass, rock and path blend on one ground.

**Scope:** (the Render/World track reviews it)
- Up to four materials for a world, with room in the file's version for more. Weights of 8 bits each, one texel per metre, 257 × 257 for a sector, with the shared edge repeated as for heights.
- They are **a file of their own** beside the heights, so painting cooks no collision and the client's start does not read them. A sector without one has the first material and costs nothing.
- The full weights load and leave with a sector's cells. The far mesh uses 65 × 65 of them, always loaded: 17 MiB for the world.
- The one G-buffer shader blends them, near and far, and divides by their sum. They are not compressed, so a shared edge is the same on both sides.
- A paint mode with the same brush: pick a material, add, take away, smooth. Weights at a texel add up to 255. Undo and saving as in M18.9.
- `big-world --painted` paints every sector.

**Out of scope:** blending by height, tessellation, footstep sounds by material, painting props.

**Depends on:** M18.9 and M16.5.

**Acceptance:**
- A scripted stroke over a corner of four sectors matches its golden weights; undo restores the bytes; no collision is cooked.
- Golden: a painted ground near and far, without a line at sectors or where the far mesh starts.
- The painted world adds no indirect call, and at most 100 MiB of GPU memory in every frame of the headless flight. On the RTX 5080 it stays within the limits that `fly` has by then (owner's PC).

**Verify:** `cargo xtask verify`; `cargo xtask fly`, both ways.

### M18.11 Selecting and sorting

**Goal:** a scene with a thousand entities stays easy to handle. (Rest of old Task 54.)

**Scope:**
- A box with Ctrl+Alt and drag, as in Unreal, because a plain drag turns the camera (CRU-49). It also takes entities without a mesh, by their place, and of an instance the root (whichever of this and M18.5 lands second adds that).
  Shift selects a range in the outliner (CRU-51). Flat objects can be clicked (CRU-195).
- The gizmo moves, turns and scales all selected entities, as one undo step; a child of a selected one moves once. It is built on today's gizmo, whichever comes after it.
- Folders in the outliner, saved in the scene, and columns to hide and to lock. All three are editor data: undoable, kept by Play and Stop, left out by the package.
  A locked entity cannot be selected in the viewport. Play shows what the package shows. They are lists of ids, so parts of an instance can have them too.
- The outliner draws only the visible rows. Icons for what an entity is, in a quiet colour (CRU-80), and a search without a result that says so (CRU-78).

**Out of scope:** layers in the game; selecting single triangles.

**Depends on:** M18.3, and M16.1 for the package.

**Acceptance:**
- A replay selects by box and by range, moves 20 entities, a parent and its child among them, undoes it: the same bytes.
- Folders, eye and lock survive save, load, Play and Stop, and are not in the package.
- With 5,000 entities the outliner lays out exactly the rows in view.
- Goldens: a box in mid-drag, folders with both columns, a range.

**Verify:** `cargo xtask verify`.

### M18.12 Finding and explaining

**Goal:** whatever one looks for is a few letters away, and explains itself.

**Scope:** (a PR for each point, the last one first)
- The palette finds commands, assets and entities, by loose matching, recent ones first, with the shortcut on the right (CRU-75).
  Commands that do nothing are finished or taken out (CRU-59).
- Filter chips in the content browser, and a toolbar that wraps (CRU-36).
- Snapping in metres from 0.01 to 10 and a value of one's own (CRU-71).
- F1 on a component or a field opens its page, made from the doc comments. A gate check finds registered fields without one.
- Every unsaved document is copied to `.autosave/` every few minutes, never over the file, and offered after a crash. The interval is a preference.
  While playing it is the scene from before Play. A kind of document that comes later joins in its own task, with a test.

**Out of scope:** a manual; pages for menus and graph nodes.

**Depends on:** M18.3.

**Acceptance:**
- A replay finds an entity, an asset and a command, and opens each. Goldens: results, chips on, the snapping menu, an F1 page.
- 10,000 assets and 10,000 entities are searched in under 5 ms for each letter (owner's PC).
- Killed with unsaved work of each kind, the editor offers it at the next start; the files on disk are untouched.

**Verify:** `cargo xtask verify`.

### M18.13 The whole gate

**Goal:** the demo runs, and nothing was forgotten.

**Scope:**
- The demo as one scenario, on a copy of the project and with a local database. It runs with `server-gate`, because CI has no SpacetimeDB.
- The table of surfaces in `docs/EDITOR-UX.md` is brought up to date, and each one that the gate names has its golden. The panels that no test opens (CRU-143).
- What M19 and M21 build on, in `ARCHITECTURE.md`: comparing and applying overrides, tables, how a script's fields join the schema.

**Out of scope:** new features.

**Depends on:** M18.1 to M18.12.

**Acceptance:** every line of the gate, with the test that proves it.

**Verify:** `cargo xtask server-gate`; the full gate on both systems.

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
   schema of M18.2. `[Edit]` fields in the Inspector of M18.3, with undo. Marks for
   ranges, groups, tooltips and buttons.
4. **Writing scripts:** a VS Code extension (errors, completion, go to
   definition) from one language server that a script tab inside the editor
   uses too. A setting chooses between the tab and an external program. A
   graph's realm can be chosen in the editor; today a new graph is Shared and
   cannot call a script.
5. **Shipping:** scripts compiled into exported games and into the server
   module, with commands that go through Rust's checks. A test shows that a
   script error does not end an exported game.
6. **Graphs compiled through the same path.** Then a debugger, and player mods
   with everything ADR 0004, point 15 and Consequences, asks for before the
   first one ships.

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
| 54-A Component schema and Inspector undo | M18.2, M18.3 |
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
