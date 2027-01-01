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
| M16 | World: camera-relative rendering, level of detail, terrain, cooking, anti-aliasing and upscaling | Render/World | M15 | ✅ | [#115](https://github.com/nstoilov99/crusty-engine/pull/115) (plan), [#116](https://github.com/nstoilov99/crusty-engine/pull/116) and [#117](https://github.com/nstoilov99/crusty-engine/pull/117) (M16.1), [#119](https://github.com/nstoilov99/crusty-engine/pull/119), [#121](https://github.com/nstoilov99/crusty-engine/pull/121) and [#123](https://github.com/nstoilov99/crusty-engine/pull/123) (M16.2), [#127](https://github.com/nstoilov99/crusty-engine/pull/127), [#129](https://github.com/nstoilov99/crusty-engine/pull/129), [#137](https://github.com/nstoilov99/crusty-engine/pull/137), [#138](https://github.com/nstoilov99/crusty-engine/pull/138) (M16.3), [#142](https://github.com/nstoilov99/crusty-engine/pull/142) (M16.4), [#144](https://github.com/nstoilov99/crusty-engine/pull/144) and [#147](https://github.com/nstoilov99/crusty-engine/pull/147) (M16.5), [#150](https://github.com/nstoilov99/crusty-engine/pull/150) (M16.6), [#156](https://github.com/nstoilov99/crusty-engine/pull/156) (M16.7), [#157](https://github.com/nstoilov99/crusty-engine/pull/157), [#158](https://github.com/nstoilov99/crusty-engine/pull/158) and [#159](https://github.com/nstoilov99/crusty-engine/pull/159) (M16.8), [#172](https://github.com/nstoilov99/crusty-engine/pull/172), [#173](https://github.com/nstoilov99/crusty-engine/pull/173), [#174](https://github.com/nstoilov99/crusty-engine/pull/174) and [#175](https://github.com/nstoilov99/crusty-engine/pull/175) (M16.9), [#177](https://github.com/nstoilov99/crusty-engine/pull/177), [#178](https://github.com/nstoilov99/crusty-engine/pull/178), [#179](https://github.com/nstoilov99/crusty-engine/pull/179) and [#180](https://github.com/nstoilov99/crusty-engine/pull/180) (M16.10), [#181](https://github.com/nstoilov99/crusty-engine/pull/181) and [#182](https://github.com/nstoilov99/crusty-engine/pull/182) (M16.11), [#191](https://github.com/nstoilov99/crusty-engine/pull/191), [#192](https://github.com/nstoilov99/crusty-engine/pull/192) and [#193](https://github.com/nstoilov99/crusty-engine/pull/193) (M16.12), [#199](https://github.com/nstoilov99/crusty-engine/pull/199) (M16.13), [#202](https://github.com/nstoilov99/crusty-engine/pull/202), [#203](https://github.com/nstoilov99/crusty-engine/pull/203), [#205](https://github.com/nstoilov99/crusty-engine/pull/205) and [#206](https://github.com/nstoilov99/crusty-engine/pull/206) (M16.14), [#209](https://github.com/nstoilov99/crusty-engine/pull/209) (M16.15), [#217](https://github.com/nstoilov99/crusty-engine/pull/217) (M16.16) |
| M17 | Server scale II: zone databases, handoff, the MMO slice | Server | M13 | 🚧 M17.1 to M17.3 done, the rest in Linear | [#103](https://github.com/nstoilov99/crusty-engine/pull/103) (plan), [#105](https://github.com/nstoilov99/crusty-engine/pull/105) and [#106](https://github.com/nstoilov99/crusty-engine/pull/106) (M17.1), [#131](https://github.com/nstoilov99/crusty-engine/pull/131), [#135](https://github.com/nstoilov99/crusty-engine/pull/135) and [#176](https://github.com/nstoilov99/crusty-engine/pull/176) (M17.2), [#212](https://github.com/nstoilov99/crusty-engine/pull/212), [#213](https://github.com/nstoilov99/crusty-engine/pull/213) and [#214](https://github.com/nstoilov99/crusty-engine/pull/214) (M17.3) |
| M18 | Editor data model: component schema, linked prefabs, tables, brushes | Editor/Data | M12; the brushes: M16.10 | ✅ | [#118](https://github.com/nstoilov99/crusty-engine/pull/118) (plan), [#120](https://github.com/nstoilov99/crusty-engine/pull/120) and [#122](https://github.com/nstoilov99/crusty-engine/pull/122) (M18.1), [#124](https://github.com/nstoilov99/crusty-engine/pull/124) and [#125](https://github.com/nstoilov99/crusty-engine/pull/125) (M18.2), [#128](https://github.com/nstoilov99/crusty-engine/pull/128), [#130](https://github.com/nstoilov99/crusty-engine/pull/130), [#139](https://github.com/nstoilov99/crusty-engine/pull/139), [#140](https://github.com/nstoilov99/crusty-engine/pull/140) and [#141](https://github.com/nstoilov99/crusty-engine/pull/141) (M18.3), [#143](https://github.com/nstoilov99/crusty-engine/pull/143), [#146](https://github.com/nstoilov99/crusty-engine/pull/146) and [#149](https://github.com/nstoilov99/crusty-engine/pull/149) (M18.4), [#152](https://github.com/nstoilov99/crusty-engine/pull/152), [#153](https://github.com/nstoilov99/crusty-engine/pull/153), [#154](https://github.com/nstoilov99/crusty-engine/pull/154) and [#155](https://github.com/nstoilov99/crusty-engine/pull/155) (M18.5), [#161](https://github.com/nstoilov99/crusty-engine/pull/161) and [#162](https://github.com/nstoilov99/crusty-engine/pull/162) (M18.6), [#183](https://github.com/nstoilov99/crusty-engine/pull/183) and [#184](https://github.com/nstoilov99/crusty-engine/pull/184) (M18.7), [#163](https://github.com/nstoilov99/crusty-engine/pull/163) and [#164](https://github.com/nstoilov99/crusty-engine/pull/164) (M18.8), [#185](https://github.com/nstoilov99/crusty-engine/pull/185), [#186](https://github.com/nstoilov99/crusty-engine/pull/186), [#187](https://github.com/nstoilov99/crusty-engine/pull/187), [#188](https://github.com/nstoilov99/crusty-engine/pull/188), [#189](https://github.com/nstoilov99/crusty-engine/pull/189) and [#190](https://github.com/nstoilov99/crusty-engine/pull/190) (M18.9), [#194](https://github.com/nstoilov99/crusty-engine/pull/194), [#196](https://github.com/nstoilov99/crusty-engine/pull/196) and [#198](https://github.com/nstoilov99/crusty-engine/pull/198) (M18.10), [#165](https://github.com/nstoilov99/crusty-engine/pull/165), [#166](https://github.com/nstoilov99/crusty-engine/pull/166) and [#167](https://github.com/nstoilov99/crusty-engine/pull/167) (M18.11), [#168](https://github.com/nstoilov99/crusty-engine/pull/168), [#169](https://github.com/nstoilov99/crusty-engine/pull/169), [#170](https://github.com/nstoilov99/crusty-engine/pull/170) and [#171](https://github.com/nstoilov99/crusty-engine/pull/171) (M18.12), [#200](https://github.com/nstoilov99/crusty-engine/pull/200) (M18.13) |
| M19 | Offline slice: saves, navigation, game UI, gameplay nodes | Editor/Data | M16, M18 | in Linear | |
| M20 | Global illumination | Render/World | M16 | 🚧 M20.1, the rest in Linear | [#219](https://github.com/nstoilov99/crusty-engine/pull/219) (plan) |
| M21 | Claw, the scripting language | Editor/Data | M18.2 (the prototype: none) | 🚧 M21.1 done, the rest in Linear | [#65](https://github.com/nstoilov99/crusty-engine/pull/65) (M21.1) |
| M22 | Traced light: what moves, glows and mirrors, for cards with ray tracing | Render/World | M20 | in Linear | |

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
| **Render/World** | M14 → M15 → M16 → M20 → M22 | `engine/src/engine/{core,rendering,camera,world}`, shaders, the terrain runtime |
| **Editor/Data** | M18 → M19, M21 | `engine/src/engine/editor`, `crates/crusty-gui`, `crates/claw`, `crates/schema` and `crates/schema_macros` (from M18.2, changes reviewed by the Server track), the graph crates, scenes, prefabs, assets |
| **World tooling** (optional fifth agent) | world-tooling tasks of M16, the follow-up ledger | `tools/greybox_gen`, `tools/pak_tool`, `crates/cook` (from M16.1), `crates/rules` (from M16.2) |

The world-tooling role shares no files with the renderer; without a fifth
agent, Render/World takes those paths.

**What may run at the same time:**

1. M11, then M12. Nothing runs beside them, because they change CI, the
   manifests and APIs every crate uses.
2. After M12: M13, M14 and M18 together.
3. Then M17, M15 → M16, and M18 → M19 together.
4. M20 beside M17 and M19, after M16. Then M22.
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

M11 to M18 and M20 were fully specified before they began: every task had a goal,
scope, what is out of scope, dependencies, acceptance and how to verify it.

M19, M21 and M22 are outlines: goal, demo, dependencies and the numeric gate. The
scope is left open; the gate is not. The agent that starts one of them first
expands it in this file to the level of the others, as a docs-only PR that gets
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

**Track:** Render/World. **Depends on:** M15.

**Goal:** an 8×8 km world that streams, holds its detail budget at any view
distance, and has terrain; then the image is stabilised and upscaled.

**Demo:** a scripted fly-through of a generated 8×8 km world, captured by
the harness.

**Gate:** met; the numbers are in the
[close-out of M16.16](COMPLETED.md#m1616-the-whole-gate). The reasons are in
[ADR 0007](../adr/0007-large-world.md) for the world and
[ADR 0005](../adr/0005-assets-source-cache-and-package.md) for the assets.

**Done:** M16.1 A packaged game that works
([close-out](COMPLETED.md#m161-a-packaged-game-that-works)); M16.2 Sources in the project, imports
in a cache ([close-out](COMPLETED.md#m162-sources-in-the-project-imports-in-a-cache)); M16.3 The
cook ([close-out](COMPLETED.md#m163-the-cook)); M16.4 One file for input
([close-out](COMPLETED.md#m164-one-file-for-input)); M16.5 Textures
([close-out](COMPLETED.md#m165-textures)); M16.6 Precision to 16 km
([close-out](COMPLETED.md#m166-precision-to-16-km)); M16.7 Heights in the shared collision
([close-out](COMPLETED.md#m167-heights-in-the-shared-collision)); M16.8 Terrain
([close-out](COMPLETED.md#m168-terrain)); M16.9 A world of 16,384 cells, and its measures
([close-out](COMPLETED.md#m169-a-world-of-16384-cells-and-its-measures)); M16.10 Sectors to the
horizon ([close-out](COMPLETED.md#m1610-sectors-to-the-horizon)); M16.11 Levels of detail
([close-out](COMPLETED.md#m1611-levels-of-detail)); M16.12 Props and foliage
([close-out](COMPLETED.md#m1612-props-and-foliage)); M16.13 Shaders ahead of time
([close-out](COMPLETED.md#m1613-shaders-ahead-of-time)); M16.14 Temporal anti-aliasing
([close-out](COMPLETED.md#m1614-temporal-anti-aliasing)); M16.15 Upsampling
([close-out](COMPLETED.md#m1615-upsampling)); M16.16 The whole gate
([close-out](COMPLETED.md#m1616-the-whole-gate)).

## M17: Server scale II

**Track:** Server. **Depends on:** M13.

**Goal:** thousands of players in one world, across databases, without the
player noticing a border.

**What it replaces:** one database for the whole world becomes one for each zone, all
from the same module. The collision has been in a table since M17.1, and one module runs as
one zone or as four since M17.2. The client's
one connection is one to the zone it is in and one to each neighbour it can see
into since M17.3. Kept as they are: the movement tick, the three rows of a player, the near ring,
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
- After a start the module puts everybody with an open session back on the list of those
  online (`check_online_list`). Input, casts and hits on one target ask for the session, and only
  Nova and bolts ask that list.
- The spawn point is where the four zones meet.

**Decisions:** [ADR 0006](../adr/0006-zone-databases-and-handoff.md). A "decision" by
number below is one of its ten.

**Order:** by number. **Hot paths:** `game_client/` (M17.5, M17.6), the root
`Cargo.lock` (M17.1) and `tools/xtask`, where `server-gate` and `host` are this track's.
Each task starts with the part others need, in a small PR. The numbers of the
abilities are rows in each zone since M18.7, and M17.6 changes how they are cast.

**Out of scope:** publishing gameplay tables to zones (M18.7); NPCs that cross
a border (after M19); zones that split or merge while they run; trade and parties;
zones on several clusters. **Before a server is public**, and not here: the reducers
for tests that anybody may call, and a limit on the size of a call (M13.3's ledger).

**Done:** M17.1 Collision from a table
([close-out](COMPLETED.md#m171-collision-from-a-table)), M17.2 Many zones
([close-out](COMPLETED.md#m172-many-zones)), M17.3 Seeing across a seam
([close-out](COMPLETED.md#m173-seeing-across-a-seam)).

### M17.4 Handoff on the server

**Goal:** no crash and no publish loses a player or doubles one.

**Scope:**
- `transit`, `admit_player`, its outbox and its result, `take_over`, `admitted` and `moved_to`, by
  decisions 1 to 6. What travels: identity, `character_id`, `generation`, name, motion state, hp,
  mana, global and other cooldowns (each with its start and its end, M18.7), `epoch`, the last applied input, and `handoffs`. The hash of the old zone's world goes along, and one with another hash refuses.
  It travels as one value with a version, so that a later field (an inventory)
  does not change the outbox table. A cast ends with the handoff. The dead are not handed over.
- `dev_teleport` into a neighbour is a handoff too. That is how bots get to their zones, in several
  steps if they have to.
- `transit` and `moved_to` are public, and a client subscribes to its own rows, as with
  `own_player`. So the transfer id is no secret, and knowing it allows nothing.
- `take_over` needs the transfer id and the `epoch`, and works once, only for the login that the
  transfer is for. One that comes before the player is there changes nothing. Whoever logged in
  since then keeps the player.
- The wall of decision 3 and the one at the margin's outer edge in the shared movement code, on the
  server.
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
- The prediction stops at both walls of M17.4 as well.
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
- A target is named by its `ActorRef`, so by `character_id` and `generation`, or for an NPC by
  zone, `entity_id` and `generation`, in the client, the HUD and the reducer. For a player the call
  also says which zone's row the client shows, as a hint where to look first. If the target left during the cast, the
  attack follows `moved_to`.
- **Strike and Nova:** by decision 9. The target's zone checks what it has (alive, range, and
  sight for Strike), by the same code as for its own players.
- **Firebolt:** the target's zone aims, because it knows where the target is, and starts the bolt.
  A bolt that comes near a border flies in both zones; each tests its own players, and the
  first hit ends it in both. Both rows have the attack's id, and an observer sees one bolt.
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
- Two zones with different rows in `ability` (M18.7): a bolt that crosses, and a publish before it hits, give
  the numbers of its first zone in both.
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

**What was found in the code** and shapes the tasks (checked 2026-12-29 at cef4f0bb; M18.1 has since fixed the first six points
and made a build refuse a scene newer than itself, and M18.4 the places of children's bodies and the prefab of one entity):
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

**Done:** M18.1 A scene that keeps what is in it
([close-out](COMPLETED.md#m181-a-scene-that-keeps-what-is-in-it)); M18.2 Component schema
([close-out](COMPLETED.md#m182-component-schema)); M18.3 Inspector and undo from the schema
([close-out](COMPLETED.md#m183-inspector-and-undo-from-the-schema)); M18.4 Prefabs that stay linked
([close-out](COMPLETED.md#m184-prefabs-that-stay-linked)); M18.5 Editing prefabs
([close-out](COMPLETED.md#m185-editing-prefabs)); M18.6 Tables as data
([close-out](COMPLETED.md#m186-tables-as-data)); M18.7 Abilities from a table
([close-out](COMPLETED.md#m187-abilities-from-a-table)); M18.8 The table editor
([close-out](COMPLETED.md#m188-the-table-editor)); M18.9 Sculpting
([close-out](COMPLETED.md#m189-sculpting)); M18.10 Painting the ground
([close-out](COMPLETED.md#m1810-painting-the-ground)); M18.11 Selecting and sorting
([close-out](COMPLETED.md#m1811-selecting-and-sorting)); M18.12 Finding and explaining
([close-out](COMPLETED.md#m1812-finding-and-explaining)); M18.13 The whole gate
([close-out](COMPLETED.md#m1813-the-whole-gate)), with the test for each line of the gate.

**Measured on the owner's PC** (2027-01-01): the speed of the brush, of painted ground and of the palette on the RTX 5080, in the tables of M18.9, M18.10 and M18.12 in `COMPLETED.md`.

**Order:** Where two tasks, here or in M16 and M17, may land in either order, the later one adapts and tests what they share. M21 needs M18.2, and its `[Edit]` fields M18.3.

**Hot paths:** `engine/src/engine/{plugins,physics,scripting}` and `game_client/` (M18.1 to M18.4), the ECS API (M18.1),
`game_shared` and `crates/{schema,schema_macros}` (M18.2, M18.6, M18.7), both `Cargo.lock` files (M18.2, M18.8), `game_client_net` and `server/` (M18.7, reviewed by the Server track), `crates/cook`
(M18.4, M18.6, M18.9), the terrain runtime and shaders (M18.9, M18.10, both reviewed by the Render/World track). Each goes first, in a small PR.

**Out of scope of the milestone:** gameplay tags, until something reads them; stripping Rapier from exports; the gizmo of our own (CRU-98); placing
props by hand; moving and renaming assets with their references; several people in one scene; new gameplay, such as abilities offline.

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

**Track:** Render/World. **Depends on:** M16. Carries the lighting half of old Task 49.

**Goal:** indirect light that follows time of day in a streamed world, on every card. What moves, glows or mirrors comes on top with M22.

**What it replaces:** the two colours that are all indirect light today, `ambient_above` and `ambient_below`. They are the same in a closed room and
on a field, and metal reflects nothing but the sun and the lamps. Kept as they are: the sun, the sky, the lamps and their
clusters, the shadow maps, and ambient occlusion for what is small.

**Demo:** the harness captures a house with a window, and a closed room beside it, from morning to dusk, inside and outside, and a walk through a village of about 1,000 houses.

**Decided before the plan:** the technique is irradiance probe volumes. Hardware ray tracing is used only to update probes faster, behind a player
setting. Image-based lighting from the sky and reflection probes land here too.

**Gate** (the first six lines were fixed with the outline):
- Tier 2, at 1080p on the RTX 5080: probe update and sampling together at most 2.0 ms.
- Probe memory at most 256 MB on the GPU for the loaded region, inside the 3 GB cap.
- Indoor fixture (a closed room, sun outside): mean interior irradiance at most 2% of the exterior's, and no interior pixel above 5%.
- Outdoor fixture: total indirect energy within 10% of a converged high-density reference.
- Streaming: with the camera stopped, a cell arriving changes mean frame luminance by at most 2%.
- The floor-preset result is recorded as a diagnostic.
- M16's flight holds its gate with indirect light on: calls, triangles, memory, streaming times, missing cells, and 3 ms for the whole GPU frame.
- All of this on a card without ray tracing.

**What the gate's words mean:**
- **Update and sampling** is everything that M20 adds to the GPU frame: the sky's light, the relighting, what the lighting pass takes longer, and the reflections. It is the difference of two
  runs over the same frames, with all of M20 on, and with a switch for the benchmark that leaves out all of it, M20.4 too, in the same build. The hour moves. p50 and p99 both hold 2.0 ms, in the village while one moves through it at 20 m/s, in the flight and in the closed room. The
  worst frame is written down beside them.
- **The village** is 9 × 9 cells with 13 houses in each, in the middle of a streamed world of 16 × 16 cells, made from a seed by the generator of the big world. Its houses are entities. It fills the pool to 94%; the flight has 15% of its probes.
- **Probe memory** is every buffer and image that M20 makes, the reflections and what is being loaded too.
- **Irradiance** is the light that arrives at a surface, in luminance, before its colour, ambient occlusion, exposure and tone mapping. It is the indirect light, inside with
  the bounce of any sun that the probes let in, outside without the direct sun, which is the stricter reading. What the sun's own shadow lets through a thin wall is there today, and nothing here changes it: it is written down, not held.
- **Measured at points, not in pictures:** each fixture has a list of points spread evenly over its surfaces, in the closed room one for every 5 × 5 cm and all along its corners. A test shader calls the same function as the lighting pass and
  gives floats. "No interior pixel" is no such point, and no pixel of the irradiance view from four places in the room.
- **The closed room** has walls of 20 cm, no opening and no lamp. It is built three times, 0, 25 and 50 cm off the probes' grid, and each has to hold, with the camera inside and 30 and 100 m away.
- **The hours** are 7, 9, 12, 15 and 17:30. The sun is up from 6 to 18, and low at the first and the last. Every line with a fixture holds at each.
- **The reference** is a path tracer on the CPU, over the drawn triangles with their colours and under the same sky. It counts as converged when twice the samples change no point's value by more than 1% of the mean.
- **Energy** is the sum of the irradiance over the outdoor fixture's points. As errors with both signs cancel in a sum, 95% of the points have to be off from the reference at the same point by at most 25% of its mean as well. The spike may make that tighter, not looser.
- **A cell arriving:** the last frame without the cell against the one in which its probes are loaded, lit and fully shown, with everything else held still and a fixed exposure, in linear light. No frame between is farther off than 2% either. It holds for
  every crossing of the flight, and in the village for cells with houses in view, those too whose probes only get closer or wider.

**Approved by the owner on 2027-01-01,** with this plan: what the sun's own shadow lets through a thin wall is written down and not held; of the three candidates only the expected one is built, and the others are worked out; the
exposure that adapts (M20.11); and two stages: M20 runs on every card, and M22 puts traced light on top for cards with ray tracing. No ray is traced on the GPU within M20.

**What was found in the code** and shapes the tasks (checked 2027-01-01):
- The lighting pass has one line for indirect light: a mix of two colours by the normal's height, times albedo and ambient occlusion. Metal gets it like paint does, and there is no
  indirect highlight (`lighting.frag`).
- `ambient_below` has the sun's bounce from the ground in it, and `ambient_above` some extra light at night, so that one sees something (`atmosphere.rs`). The sky's own function has neither, and gives the horizon's colour below the horizon.
- The sky's colour for 128 × 128 directions of the upper half is worked out each frame on the GPU (`sky_pass.rs`).
- The cascades are boxes around the camera, not around what it sees. So the shadow map also answers for what is behind it, up to about 470 m away. But its filter is 8 texels wide: 16 cm, 47 cm, 1.4 m and 4.2 m. From the second
  cascade on that is more than a wall of 20 cm.
- The G-buffer's only normal has the normal map in it (CRU-159). Its target has four half floats and uses three, so two normals fit.
- The cook of collision is no source for what a probe sees: 64 of the 80 props in a cell of the big world have no collision, and a collider may have no picture.
- The ground's colour comes from painted weights where a world has them (M18.10), not from one material.
- No lamp casts a shadow, so its light goes through walls today. The lamps' clusters are cut from the view: behind the camera there are none.
- The flight crosses both edges of a cell at once, each 1.5 s. Then 9 cells are new in the 5 × 5 around the camera, and 13 in the 7 × 7 that are asked for.
- Most scenes have no streamed world and so no cells: what somebody begins in the editor, for one.
- Exposure is fixed in the floor preset, and the automatic one jumps at once. A room with one window is 20 to 100 times darker than the field outside.
- Lavapipe allows 128 MiB for one storage buffer.

**The budget, worked out before the spike.** A probe keeps what it sees in 64 directions, 8 bytes each for distance, colour and normal, and about 100 bytes for the light that arrives there. They stand every 4 m, in three layers above
the ground, and every metre around what is built; 2 m instead of one outside the 3 × 3 cells around the camera.

| The village, with one ring more than is shown: 7 × 7 cells | Probes | |
|---|---|---|
| Open ground, 49 cells | 38,000 | 23 MB |
| 117 houses in the 3 × 3 cells nearby, 1,152 each (10 × 10 × 6 m and a metre around) | 135,000 | 82 MB |
| 520 houses farther out, 144 each | 75,000 | 46 MB |
| The pool, which is fixed | 262,144 | 161 MB |
| 16 reflections, as captured and as lit | | 30 MB |
| Left for uploads, tables and the sky's pictures | | 65 MB |

| Work | |
|---|---|
| Relighting the whole pool over 16 frames | 1.05 million places in a frame, each with one look at the shadow map |
| Capturing for the flight at 60 m/s | 13 cells in 1.5 s, 0.4 million rays each second |
| For the village at 20 m/s | 1.5 million rays each second. A thread does 1 to 3 million |
| The time, as a first share-out | the sky 0.15 ms, relighting and sampling 1.5, reflections 0.35. Only the sum binds |

In the package the ground's probes alone would be 6.4 GB for the 8 km world. So probes are captured while a cell loads, as its ground is made, and are not in the package.

**Order:** by number. M20.3 and M20.4 need nothing of the spike and may go first or beside it. **The PR with ADR 0009 rewrites the later tasks** wherever the choice or its numbers differ from what is written here, and their issues. If nothing holds the
gate, work stops and the owner decides. A task that makes a pass slower on purpose says by how much, and the baseline is taken anew with the owner's yes when it merges, so that `bench --check` keeps its worth.

**Hot paths:** `FramePacket` (M20.4, M20.6, M20.7, M20.9), the ECS components with the scene format (M20.9), `game_client/` (M20.6). The Editor/Data track reviews M20.10. M19 may run at the same time.

**The owner's PC** decides M20.2, M20.7, M20.8 and M20.12. The times of the other tasks are measured together with those.

**Out of scope of the milestone:** M22, which has light that moving things block or bounce and the light of glowing materials (until then a room behind a door has the sky's light that it has with the door open); shadows of lamps; what the sun's own shadow lets through a thin wall; closer probes for houses that are props; mirrors; light shafts; clouds, moon and stars; a map of how much sky far ground sees, unless the streaming line needs it; a component to set the density of probes by hand.

### M20.1 The reference, and what is measured

**Goal:** the right light is known before anything tries to match it.

**Scope:**
- `crates/light_trace`, without the engine: a tree over triangles with colours, rays, and a path tracer for a sky, a sun and lamps.
- What stands still and is drawn, as triangles with colours, for a scene: the ground with its paint, the props, and visible meshes that are not skinned on entities with `StaticCollision` or a static body. A colour is the mean of the texture, taken when it
  is imported or cooked.
- The fixtures as scenes: the closed room, a room with one window and a red wall, and an outdoor one with a hill, three houses and coloured walls. The rocks of the big world stand in the
  outdoor one too. The village, by `cargo xtask big-world --village`.
- The lists of points, the test shader that reads the lighting pass's own function there, and `bench` scenes for the closed room and the village.

**Out of scope:** probes; any change of the picture.

**Depends on:** nothing.

**Acceptance:**
- The tracer gives the known answer within 0.5% for a plane under an even sky, and for a closed room with an albedo of 0.8 and light from everywhere: five times the first light.
- Its tree finds what going through every triangle finds, for 100,000 seeded rays, hits and misses, on Linux and Windows.
- The test shader gives today's two colours for today's light. In the reference no light gets into the closed room, and through a hole some does.
- What the sun's shadow lets into the closed room today is written down, at the five hours and for the camera at each place.
- A prop without collision is in the triangles, and a collider without a mesh is not.

**Verify:** tests of the crate and on a device.

### M20.2 Spike: where a probe's light comes from

**Goal:** the choice is made by numbers, before anything is built on it. What it builds is thrown away but for ADR 0009.

**Scope:** the three candidates of the outline.
- **Captured and relit,** built roughly, at the size of the full pool: what a probe sees is traced once, on a worker. Each frame lights a part of it with the sun, the sky and the probes' own last light, which gives every further bounce. Nothing
  depends on the hour but the light, so it follows every hour and every weather. Expected to win.
- **Baked for hours of the day,** worked out with the reference alone: the error between two stored hours, and the bytes in the package.
- **Traced anew in each frame,** worked out from the rays that a software tracer does on the GPU, as cards without ray tracing must do it. It would see doors and characters.
- For the first: 64 directions a metre apart against 256 directions two metres apart; whether the captured distances keep light from going through a wall; one look at the shadow map for each captured place;
  rays each second on both machines; thirteen cells arriving at once, and how many rounds of light they need.
- ADR 0009 with the numbers, the choice and its reasons, and the budget above worked out again.

**Out of scope:** streaming, the editor, a finished look, rays on the GPU (M22.1).

**Depends on:** M20.1.

**Acceptance:**
- One table with, for each candidate: time on the RTX 5080 with a full pool, memory, bytes in the package, time to make a cell, and the error against the reference at the five hours. What is worked out and not measured is marked.
- The chosen one holds the gate's lines for time, memory, indoors and outdoors, with 0.35 ms and 30 MB kept free for the reflections. One that misses a line cannot be chosen.

**Verify:** the table with the commands that made it; the owner's PC.

### M20.3 The surface's own normal

**Goal:** a normal map shades a surface, and does not shadow it. Takes in CRU-159.

**Scope:** the normal before the map goes beside the one after it into the G-buffer's target, each as two half floats; the sun's shadow offset and ambient occlusion read the first, and so will the probes.

**Out of scope:** a further target; CRU-246.

**Depends on:** nothing.

**Acceptance:**
- On a flat floor whose normal map tilts by 30°, shadow and ambient occlusion each give what they give without the map, within 1 of 255, while the light on it does change. A box on that floor still throws both.
- Scenes without normal maps differ from their goldens by at most the golden tolerance.

**Verify:** `cargo xtask verify`, with ambient occlusion on.

### M20.4 The sky as a light

**Goal:** metal and gloss show the sky, and every surface gets the sky's light by what it faces.

**Scope:**
- The sky's picture in rougher and rougher steps, made by compute as the sky itself is, and how much of it a surface reflects, as a formula.
- Diffuse light from any direction instead of a mix of two colours. Below the horizon it is that of a lit ground, as `ambient_below` has it, and the extra light at night stays. Metal gets no diffuse light any more.
- A scene without a `Sky` keeps its two colours, for the reflection too. Particles get the mean of all directions.

**Out of scope:** what hides the sky: indoors, metal shows it until M20.6.

**Depends on:** nothing.

**Acceptance:**
- The reflection equals a sum of 10,000 weighted samples through the same surface model that the sun has (`reflected` in `lighting.frag`), within 5% of the mean, at five values of roughness, three hours, and up to 45° from straight on.
- The diffuse light equals such a sum within 2%, for what faces up, down and to four sides.
- On a flat field in the open the light from above is that of before, within 5%, by day and by night.
- Goldens change once in this PR, with a word for each reason.

**Verify:** tests on a device; `verify`.

### M20.5 Probes: where they are, and what they see

**Goal:** a cell gives its probes, and each one what it sees.

**Scope:** as ADR 0009 chose. Expected:
- Probes every 4 m above the ground. What an entity from M20.1's list fills, and a metre around it, has them closer. Props and ground do not make a block closer, so a field of rocks stays cheap. The wider probes are every second of the closer ones, so what is there stays when a cell gets the closer ones. A probe inside something solid moves out or is left out.
- The capture on a worker: a pure function of the cell, what stands around it, and its colours. A ray that meets nothing in 192 m sees the sky.
- A scene without a streamed world has the same cells of 64 m over what stands in it, all of them loaded.
- When the pool is short, the farthest cells get fewer probes, never none, by a rule that gives the same in each run.

**Out of scope:** light; the GPU; the streamer.

**Depends on:** M20.2.

**Acceptance:**
- The same cell gives the same bytes, in whatever order the workers finish, on Linux and Windows.
- What a probe keeps is what going through every triangle gives for its directions, in all fixtures, with the paint of the ground.
- No probe in the closed rooms sees the sky, at all three places on the grid.
- On one thread of the build server a cell of the flight takes at most 0.1 s, and one of the village at the near density 1 s, so that two threads are in time, also while two others build.
- The flight has at most 40,000 probes, and the village fits into the pool without the rule for a short one. A test takes the rule with a smaller pool.

**Verify:** tests.

### M20.6 Light from the probes

**Goal:** the picture has the sky's light as far as it gets there, and none behind a wall.

**Scope:**
- The pool on the GPU, with a fixed size and in parts that lavapipe can bind, and how a place finds its probes.
- The lighting pass reads the eight around a place, off the surface by its own normal, and leaves out those that do not see it. Where none of them does, there is no indirect light. The light of M20.4 is only for what lies outside
  of all loaded cells or above all probes, with a soft passage.
- The sky's reflection is held back by how much sky the probes see in that direction, so metal in the closed room does not show it.
- A debug view for the irradiance, and `indirect_light` in the quality presets, on in the floor preset.
- Moving meshes read the probes as all else does, and a particle once for itself. Without a `Sky`, the scene's two colours are what comes from outside.
- Until M20.8 a streamed world has the probes around its start, all loaded before the picture.

**Out of scope:** the sun and the lamps in the probes.

**Depends on:** M20.3, M20.4, M20.5.

**Acceptance:**
- The gate's indoor line under the sky alone.
- The room with a window under an even sky: 95% of its points off by at most 25% of the reference's mean.
- Along a line over a floor, and across the edge of a cell and of a closer block, no step between two points 10 cm apart is larger than twice the reference's or 1% of the mean.
- With the setting off, the pictures of M20.4, byte for byte.
- An upload in a frame that is lost, a place in the pool that is used again, and a changed window size leave the next frame as it is without them.

**Verify:** tests on a device; `verify`; `smoke`.

### M20.7 The sun, bounces, lamps and the hour

**Goal:** indirect light follows the sun through the day, and lamps through the night.

**Scope:**
- Each frame lights a part of what the probes see, in turn: with the sun and one look at its shadow, the sky, the probes' light of the frame before, and the lamps near them, from a list for each cell.
- The turn moves on when the GPU got the work, not with the number of the frame.
- A scene that starts, and a cell that arrives, is lit round after round until one more changes less than 0.4%. Only then it shows. For the cells that work comes out of a share that each frame has, which the spike sets: 89,000 probes in the village
  each time one crosses a cell's corner.

**Out of scope:** shadows of lamps: a lamp's bounce goes through a wall where its direct light does.

**Depends on:** M20.6.

**Acceptance:**
- The gate's indoor and outdoor lines. Its time and memory in the closed room and around the start of the village, less the 0.35 ms and 30 MB for the reflections.
- In the room with a window 95% of the points are off by at most 25% of the reference's mean, and the mean within 15%. The wall beside the red one is red by the reference's share, within 15%.
- At 20 places in that room, with the hour moving by a minute at a time from 7 to 17:30, no step is larger than twice the reference's or 1% of the noon value.
- With a day of 10 minutes at 30 frames each second and a full pool, the light is at no time farther than 5% of the noon value from where it would be if the hour stood still.
- A closed room with an albedo of 0.8 and a lamp comes within 10% of the reference, and changes by less than 0.1% in the last 5,000 of 10,000 frames.
- A lamp behind the camera lights the wall in front of it by its bounce, and 1.5 s after it is switched off at most 5% of that is left, at an albedo of 0.5 and 60 frames each second.
- In each fixture the frame in which the scene starts is within 2% of the 200th.

**Verify:** tests against the reference; scenarios at the five hours; `bench` on the owner's PC.

### M20.8 Indirect light in the streamed world

**Goal:** probes come and go with their cells, and nobody sees it.

**Scope:**
- What leaves the pool is freed before what comes is made.
- The streamer asks for the probes of a cell one ring early, as it does for collision, after the ground and before the small props. Near the camera they come at the closer density.
- A cell that arrives passes from the light of outside to its own.
- `fly`, `detail.rs` and `is_loading` know a cell without lit probes, and the counters have the probes, their memory and the time of the start.
- One call, `changed(box)`, makes the probes of the cells around a place again, for a game that takes away a wall or cuts a tree (M19, M21).
- "What a cell can carry" in `ARCHITECTURE.md` gets a second way beside a rule of the cook: made while the cell loads.

**Out of scope:** light from probes beyond the 5 × 5 cells. Those of the ring around them are only made ready.

**Depends on:** M20.7.

**Acceptance:**
- The gate's streaming line, and its time in the flight and in the village.
- A wall that is taken away with `changed` lets the light in within 1 s, and what stood there before and after counts for which cells are made again.
- The flight holds M16's gate with indirect light on, without and with a window, with paint, and with everything one frame of 250 ms late. The village does at 20 m/s.
- 100 rounds in and out of a few cells leave the memory and the pool as after the first.
- The big world is ready at most 1 s later than without.

**If the cells come too late** on the owner's PC with the threads that there are, the density falls. Capture through rays then comes with M22.

**Verify:** `cargo xtask fly --headless`, with `--slow 1` and `--painted`; `fly` on the owner's PC.

### M20.9 Reflection probes

**Goal:** a shiny floor shows its room.

**Scope:**
- A component with a box, `ReflectionProbe`. What it sees is captured as the probes' is, 128 × 128 for each of six sides, and lit by the same code, one side in a frame, in rougher and rougher steps.
- The reflection is bent to the box, as the walls are nearer than the sky, and fades out at its edge.
- Without one in reach: the light of the probes from that direction for rough surfaces, and the sky as far as they see it.
- At most 16 near the camera.

**Out of scope:** moving things in the reflection; water and mirrors; textures, for the capture has one colour for a material.

**Depends on:** M20.7.

**Acceptance:**
- A ball of metal in a room of six colours has each where the reference has it, within 10% of its light at 20 places, at a roughness of 0.1 and 0.5.
- In the closed room a ball of metal gets at most 2% of what the same ball gets outside.
- A box that comes, goes or is replaced by a nearer one leaves nothing of the old picture.
- The gate's time and memory, with 16 boxes in the village.

**Verify:** tests on a device; scenarios; `bench` on the owner's PC.

### M20.10 Indirect light in the editor

**Goal:** whoever builds a level sees its light at once and never presses a button for it.

**Scope:**
- What is moved, added, deleted, or given another material makes the probes around it again in the background, after the drag and not during it, and so do both brushes. The old light stays until the new one is there.
- `ReflectionProbe` in the Inspector, with its box in the viewport.
- The probes as small balls in the View menu, and a line in the status bar while probes are made.

**Out of scope:** light painted by hand.

**Depends on:** M20.8, M20.9.

**Acceptance:**
- A wall of Greybox that is moved has its new light within 1 s after the mouse is let go, on the owner's PC. The main thread only hands over the work, which a test checks.
- Undo gives the light of before, also while the work for the change is still going on. A save writes nothing of it into the scene.
- What the editor shows and what a packaged game shows are the same, within the golden tolerance.

**Verify:** editor scenarios; by hand on the owner's PC.

### M20.11 Eyes that get used to the dark

**Goal:** one can see in a room with a window, and the field outside is not white. No line of the gate needs it. It is here because a room with the right light is nearly black beside a field in the sun.

**Scope:** the automatic exposure moves slowly from one brightness to the next, faster towards the light than towards the dark, within two limits; a cut sets it at once. It is on in the demo's scenes and a setting everywhere else.

**Out of scope:** exposure for a part of the picture.

**Depends on:** M20.7.

**Acceptance:**
- From outside into the room with a window the picture reaches 90% of its final brightness in 1 to 2 s, never goes past it, and is the same at 30 and 120 frames each second.
- After a cut the first frame has the exposure that a camera would have that was always there.
- With a fixed exposure no picture changes.

**Verify:** tests on a device; a scenario that walks in and out.

### M20.12 The whole gate

**Goal:** M20 is measured.

**Scope:** every line of the gate on Linux and on the owner's RTX 5080; the demo's scene and its captures; the old scenes' times before and after, for the owner to accept, and the new baseline; the floor preset's result as a diagnostic.

**Out of scope:** new features; a line that fails goes back to its task.

**Depends on:** all of the above.

**Acceptance:** the gate.

**Verify:** on Linux the lines for memory, indoors, outdoors, streaming, and the flight without a window; `verify`, `verify --packaged` and `smoke`. On the owner's PC the times, `fly` in a window, `bench`, and the same lines once more.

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

## M22: Traced light

**Track:** Render/World. **Depends on:** M20. An outline: the agent that starts it expands it first.

**Goal:** the effects of Unreal's Lumen, at a cost like Lumen's: light that answers at once to all that moves, glows or opens, and reflections of the real scene.

**Decided by the owner on 2027-01-01:** it needs a card with ray tracing and is a player setting. Cards without it have M20's light and rays over what is on the screen. A tracer in software, as Lumen has with distance fields, is not built. Decision 5
of [ADR 0003](../adr/0003-2026-11-audit-settled-decisions.md) holds: ray tracing is a player setting and never required.

**How it stands on M20:** a ray that hits something gets the sun, the lamps and the glow there, and everything after that bounce from M20's probes. So one bounce is traced. For the rest the probes have to know what M22 adds: glow goes into their
relighting, and a door that moves makes the probes that see it again, through rays (`changed`, M20.8).

**Tasks known now, in order:**
1. **M22.1 Spike,** right after M20.2 and beside M20's other tasks, and thrown away: one ray for every four pixels against the village, lit where it hits, and 50 characters whose structures are built again in each frame. It gives the time and the memory, and the
   owner sets the 3.0 ms below once more.
2. **Structures for what is drawn:** one for each mesh, one for each moving character, and one over the instances, kept up while cells stream.
3. **What a ray gives:** colour, glow, sun and lamps where it hits, and M20's light.
4. **Light for each pixel:** some rays from places on the screen, kept over several frames and filtered. Here doors, characters, glowing things and fine corners come in.
5. **Shadows of lamps** by a ray, so that they no longer shine through walls.
6. **Reflections:** the same for smooth surfaces, down to a mirror.
7. **Rays over the screen** for cards without ray tracing.
8. **The setting,** in the game and the editor, and the whole gate.

**Demo:** the house of M20 with a door that opens, a character that walks through, a lamp shade that glows and a wet floor.

**Gate:**
- Tier 2, at 1080p on the RTX 5080: everything that M20 and M22 add to the GPU frame together at most 3.0 ms, p50 and p99, in the village with 50 characters. Without ray tracing, with the rays over the screen, at most 2.7 ms.
- At most 512 MB on the GPU beside M20's 256, inside the 3 GB cap.
- In the closed room a door opens: after 0.5 s the light at 95% of the points is off by at most 15% of the reference's mean. It closes: after 0.5 s M20's indoor line holds again.
- A panel that glows, as the only light of a room, and a character between it and a wall: the same limits.
- A lamp lights nothing in the room behind its wall, by itself or by its bounce.
- A mirror on the floor shows a walking character where the reference has it, in every frame.
- A still picture does not flicker: from frame to frame no pixel changes by more than 2% of the picture's mean.
- With the setting off, M20's gate holds as it did. With it on, the whole GPU frame of the village and of the flight is at most 4 ms.
- As a diagnostic: the time of Lumen on the same PC, in a scene like the village, at High and at Epic.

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
| The Windows job runs on `windows-latest`, a label GitHub moves (Windows Server 2025 with Visual Studio 2026 today); the Linux job is pinned | The day the label moves and the job breaks |
| The Windows job downloads a fixed Vulkan SDK and lavapipe. A newer SDK brings a newer validation layer, which may report errors the old one did not | A PR of its own when either is raised |
| A capture shows the Assets grid with one tile and no long list. A hash-ordered list in a panel no scenario captures would go unnoticed | The first scenario that captures that panel |
| GPU particles take free slots in thread order, so a scene with emitters is not byte-identical between runs. The scenario `main` has a tolerance for it | The first scenario whose particles must match exactly |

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
