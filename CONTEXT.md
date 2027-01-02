# Glossary

Domain language for the engine. Terms are canonical — code, docs, and
conversation use these words with exactly these meanings.

## Graph framework (Task 40 / 45-A)

- **Graph document**: the domain-agnostic node/edge/variable container
  (`GraphDoc`). Domains (scripting, animation) bring node libraries and
  runtimes; the document format is shared.
- **Script graph** (`.graph`): a graph executed by the interpreter — event
  entry points, exec flow, effects.
- **Subgraph** (`.subgraph`): a reusable graph with a declared interface,
  inlined into hosts at compile time.
- **Realm**: where a node/graph may execute (Editor / Client / Server /
  Shared). Authority violations are caught at edit time.
- **Effect**: the only way a running graph touches the world — an emitted,
  applied-by-the-runner action. Graphs never mutate directly.
- **Activation**: one execution thread of a graph instance, spawned by an
  event, with its own frames/locals; suspends across frames when latent.
- **Per-object variable**: a graph variable that each object running the graph
  sets for itself, in its Details. The scene saves the value; the graph has the
  default. For a variable that is an object, "not set" is nothing, never Self.

## Scripts (M21)

- **Claw**: the engine's scripting language; a `.claw` file is translated to
  Rust and compiled. Not a graph: "script graph" still means a `.graph`.
- **Script**: one `.claw` file with at most one component in it. Attached to
  an entity, the component's fields are state that entity has of its own. A
  file with only functions cannot be attached.
- **Mark**: a word in brackets that exposes script code to the engine
  (`[Edit]`, `[Node]`) or says where it runs (`[Client]`, `[Server]`,
  `[Shared]`, as realms do in graphs).
- **Rust mark**: the other direction, on a Rust component or function: offers
  it to scripts, and says whether mods may use it too. Not built yet (M21).
- **Reload**: swapping a script's new version into the running game, keeping
  its fields by name and type. A field still at its old default takes the
  new one.
- **Plugin**: engine functionality in Rust (`EnginePlugin`, `docs/PLUGINS.md`)
  that the developer of a game chose and built in. Trusted, like the game's own
  scripts.
- **Mod**: Claw source and data for a finished game that reaches players
  without going through its developer (a server sends it, a player installs
  it), so it is never trusted, whoever wrote it (ADR 0004, point 15). None
  exist yet.

## Animation (Task 41)

- **Animation graph** (`.animgraph`): a graph asset evaluated per frame to
  produce a Pose for a skeleton. No exec wires; distinct asset type sharing
  the graph framework.
- **Pose**: an array of local bone transforms (SQT per joint) for one
  skeleton — the value flowing through animation wires; finalized into the
  skinning palette.
- **Clip**: an animation, as a rule one in a source file (`Defeated.fbx#Walk`) —
  per-bone keyframe channels with a duration. Source formats glTF/FBX.
- **State**: a discrete character mode (Idle, Locomotion, Jump) inside an
  animation graph's state machine; contains a blend tree.
- **Transition**: a node between two states carrying a blend duration and
  priority, whose condition is a boolean **rule graph** — pure logic nodes
  wired into the transition's Bool input (Unreal-expressive; on-canvas).
- **Blend tree**: the pose-producing node network inside a state (clip
  nodes, 1D/2D blends) evaluated recursively into one Pose.
- **Parameter**: a named, typed value (Float/Bool/Trigger) the animation
  graph reads and gameplay writes — the only bridge between gameplay and
  animation. Gameplay never touches states directly.
- **Trigger**: a one-shot parameter that stays set until a transition
  consumes it (consume-on-transition — buffered, never silently lost).
- **Any State**: a special source node whose outgoing transitions apply
  from whatever state is active (death/hit from anywhere); the only
  transitions allowed to interrupt a running transition in v1.
- **Anim event** (notify): a marker at a time in a clip that fires an event
  when playback crosses it (footsteps, hit frames).
- **Play-once slot**: the single override channel that plays a clip over
  the base result (attack over locomotion), then returns.
- **Sync group** (minimal form): normalized-phase matching between clips in
  one blend node so cyclic clips blend without stutter.

## Assets and packaging (M16)

Decided in ADR 0005 (`docs/adr/`), built in M16. These terms describe the
target; the ADR's Context says what the engine does today.

- **Source file**: the file a model is imported from (`.fbx`, `.glb`, `.gltf`,
  `.obj`). Not for the packaged game, which loads the import result.
- **Import cache**: the meshes and clips made from source files. Not in Git;
  deleting it loses nothing.
- **Content**: every asset made for the game, in any folder: what the editor
  saves for it, import results, and what tools such as `greybox_gen` make. Not
  content: source files, player settings, deployment config and the editor's own
  files (layout, preferences).
- **Import settings**: how a source file is imported, with the edits made by
  hand on the result. In Git, beside the source file (`Duck.glb.import`).
- **Player setting**: what the player's game saves, such as a graphics option.
- **Deployment config**: what whoever ships or hosts the game sets
  (`net_config.ron`). Text beside the executable, never cooked.
- **Cook**: turning content into the form the packaged game loads.
- **Pak**: an archive that the packaged game loads cooked content from
  (`game.pak` today).
- **Package**: the folder a player gets: the game without the editor, its pak and
  the deployment config, if it has any. `cargo xtask package` makes it.

## Described data (M18)

Decided in ADR 0008, built in M18.

- **Schema**: the description of a type's fields (key, kind, unit, range, group, help). Made from a
  Rust struct, or while the program runs, as for a script.
- **Kind**: what a field holds, such as a colour, an angle or a reference to an entity.
- **Component registry**: the engine's list of the components it can save, edit and add.
- **Value**: a component, or a part of one, as data: what files, copies and undo carry.
- **Kept part**: what a file says that this build does not know. It does nothing, and is written back.
- **Prefab**: a file with a tree of entities. A **prefab instance** is one placed in a scene or in
  another prefab: a link, and what is different. Not "prefab" for the placed one.
- **Override**: one difference between an instance and its prefab. Found by comparing. When one begins
  and ends: ADR 0008, decision 10. An **unused override** is one whose target the prefab no longer has.
- **Apply**: to write an override into the prefab. **Revert**: to take it back. **Unlink**: a command that makes one instance plain entities, one level; instances inside stay linked.
- **Scene document**: what a scene's tab edits: entities, their order, folders, links, changed ground. Commands work on it.
- **Variant**: a prefab whose root is an instance of another.
- **Resolve links**: to turn all links of prefabs, however deep, into plain entities, from data to data, for loading, cooking and the package.
- **Table**: a file with rows of one Rust struct. The one on the server is always a **database table**. A **row key** names a row and never changes.
  A **data asset** is a file of a type that allows exactly one row.
- **Publish data**: to put a table's rows into a running database. Not publishing the module.
- **Stroke**: what a brush does from press to release; one undo step.

## Zones and players (M17)

Decided in ADR 0006, identity in `docs/roadmap/M5-WORLD-IDENTITY-CONTRACT.md`, built in M17.

- **Zone**: a part of the world that has a server database of its own, and that database.
  Its number is the `zone_id`. Not a dock's drop zone, which is only in UI paths.
- **Start zone**: zone 0. New players start there, and only it makes real characters. Its database
  is named like the world.
- **Cell**: a square of 64 m, the unit of collision, streaming and subscriptions. A zone is a set of them.
- **Border**: the line between two zones. It is **open** or **closed**, by the table `border`: a
  closed one is a wall 3 m outside the zone, and the table says why: the next zone is **full** or
  **silent**. Whoever stands at that wall is **held back**. Not "seam", which only the tasks and the gate of M17
  are named after.
- **Margin**: the cells that touch a zone from outside, corners included. The zone has their
  collision, but does not own them.
- **Area** of a zone: its own cells and its margin.
- **Near ring**: the 3 × 3 cells around a player, whose people the client has in full
  detail. "Near radius" in the gate of M17.
- **Far ring**: the cells two and three away, of which the client has rough positions only.
- **Link**: a client's connection to one zone. It has one to its own zone, and one to each **neighbour** that it looks into.
- **Handoff**: one zone gives a player to a neighbour, who then has a new `entity_id` and is
  the same character.
- **In transit**: from when the old zone lets a player go until their client has them again, or
  they are offline.
- **Transfer id**: names one handoff: the old zone's number and a count that goes up.
- **Actor**: a player or an NPC, whichever zone has them (`ActorId`). One life of them is an
  `ActorRef`. A **`NetId`** names one life of a row of one zone.
- **Target**: whom an attack is at: an `ActorRef`, and the zone in which the client sees them.
- **Attack**: one use of a hostile ability, with an **attack id** that is the same in every zone it gets to. A Strike at somebody in one's own zone needs none. (In the server's code an `Attack` is what one zone tells another of one. A Firebolt can be three: the launch, a copy, its end.)
- **Projectile**: what a Firebolt launches, and what a client draws. Short: bolt. One projectile has a public row in each zone that it comes near.
- **Flight**: a **projectile** as the zones know it: a private record of its start, its damage and its end, kept for a while after that. Several can have a copy of one flight, and each tests its own people.

## Light (M20)

- **Hearth**: the engine's indirect light, in the editor, the settings and the
  docs for users. M22's traced light goes by the same name.
- **Indirect light**: all light at a surface that does not come straight from
  the sun or a lamp: the sky's, and what other surfaces send on.
- **What stands still**: everything drawn that never moves, as triangles with
  a colour each. It is what indirect light meets. It is not the collision.
- **Probe**: a place in the world that knows how much light arrives there from
  every side. What it sees is captured once; its light changes all the time.
- **What is built**: an entity that stands still and is more than a metre higher
  than the ground. Probes stand closer around it. Ground and props are not built.
- **Reference**: the light that the path tracer on the CPU finds, which
  Hearth is compared with.

## Verification harness (M11)

- **Headless run**: the client or the editor started with `--headless`. It
  has no window, surface or swapchain, runs a fixed number of frames on a
  fixed time step, and exits.
- **Offscreen target**: the image a headless run renders into in place of a
  swapchain image.
- **Capture**: one frame of a headless run written to disk as a PNG, with
  its render counters in `counters.json`.
- **Frame time**: time that advances by the fixed step once per frame. In a
  headless run it replaces the wall clock for simulation, UI and editor
  timers.
- **Run seed**: the `--seed` value every random source in a headless run is
  derived from.
- **User files**: the files that remember one person's editor (window
  geometry, dock layout, preferences, key map, graph view state). A headless
  run ignores them.
- **Logical bytes**: the size the engine asked for when it created a buffer
  or image. `gpu_memory_bytes` is a sum of logical bytes, so it is the same
  on every driver.
- **Scenario**: one headless run described in `tests/visual/`: a scene, a
  build, a number of frames, and the frames to capture and compare.
- **Golden**: the committed capture a scenario is compared with: its frames
  and their counters.
- **Bless**: to replace a golden with the current capture, on purpose
  (`cargo xtask verify --bless`).
- **Reference platform**: the system whose pixels the goldens hold: Linux
  with Mesa's lavapipe at the version recorded in `reference.json`.
- **Host input**: input as the client receives it, from the window or from
  a replay (`HostInput`). Real and replayed input are handled by the same
  `handle_input`.
- **Smoke run**: the client or the editor started with `--smoke`: a real
  window and swapchain, 120 frames, one resize, and an exit code. It proves
  the window path, not what was drawn (`cargo xtask smoke`).
- **Bench scene**: a headless run whose cost is measured, described in
  `benchmarks/scenes.ron`: a scene, a preset, a number of frames.
- **Bench world**: static boxes generated from a fixed seed, not `--seed`
  (`--bench-world N`), the same on every platform. `bench_10k` and
  `bench_100k` are measured on them.
- **Collision set**: the cooked cells that a server database has in use, as a list of their
  hashes, with the hash of the whole world that clients compare.
- **Sector**: 4 × 4 cells of terrain, 256 m wide (M16). It has one file of heights, and far
  away it draws one coarse mesh instead of its cells.
- **Geometry block**: a piece of GPU memory for the vertices and indices of many meshes
  (`BLOCK_SIZE` in `geometry_store.rs`). It has nothing to do with sectors.
- **Prop**: a mesh placed in the world that never moves and is not an entity (M16.12). Not an
  *instance*, which is one drawn copy of a mesh, whether of a prop or an entity.
- **Page**: a piece of GPU memory with the props of one file, beside the ring for what moves (M16.12).
- **Skirt**: a strip that hangs from the edge of a terrain mesh and closes the gap to a
  neighbour of another level of detail.
- **Detail radius**: the 5 × 5 cells around the camera (M16). A **missing cell** is one of them
  whose own ground (not its sector's), props, textures and collision are not all in use in a frame.
  All 25 count, also those behind the camera and, near the world's edge, those that do not exist.
- **Near radius**: the 3 × 3 cells around a player that the client subscribes to (M17).
- **Rule**: a step of the import or the cook. It turns inputs into outputs, says what it
  read, and runs again only when that changed (M16.2).
- **Local light**: a point or a spot light, as the renderer gets it: with a place and
  a radius. The sun is not one.
- **Sky**: the component that gives a scene an hour, and by it the light outdoors. The
  sun is still the scene's directional light.
- **Light cluster**: a tile of the picture between two depths, with the local lights that
  may reach it.
- **Shot**: a world and the camera that shows it. What the renderer keeps from
  one frame for the next ends with the shot; `GameWorld::camera_cut()` starts another.
- **Velocity target**: how far each pixel's surface moved on screen since the
  last frame, in render pixels.
- **Visible fingerprint**: one number for the set of meshes the camera's
  culling let through, whatever order they are drawn in.
- **Baseline**: the committed times a bench is compared with, and the machine
  they were measured on (`benchmarks/baseline-5080.json`).
- **Quality preset**: a named file with the frame size and the
  post-processing settings (`presets/`). **Floor** is the one the minimum
  hardware must run.
- **Camera path**: timed positions and targets a headless run's camera
  follows (`--camera-path`).
- **Mark**: a GPU timestamp that ends a pass. A pass's time is the distance
  to the mark before it.
- **Replay**: a script that drives a headless run: steps tied to frame
  numbers (`tests/visual/replays/*.replay.ron`, `--replay`).
- **Step**: one line of a replay: input (`Click`, `Tap`, `Type`, `Drag`), a
  `Capture`, or an assert on a widget or a counter.
- **Widget path**: the name a script uses for a widget, such as
  `dock/inspector/Transform/Position/x`: the scopes it is drawn in, then its
  own name or label. Not the widget's `Id`, which is a hash that differs
  between runs.
- **UI tree**: the widgets of one frame with their paths, kinds, rectangles,
  text and state. `--dump-ui` writes it as JSON.
- **Unnamed widget**: one with neither a label nor a given name. Its path
  ends in `?<n>`, and the `AssertNamed` step and the dump tests fail on it.
- **Drop target**: where a carried dock tab can be let go: a leaf's tab bar
  or one of its five compass buttons, `dock/drop/<leaf>/<zone>` in the UI
  tree while a tab is carried.
- **Carried tab**: a dock tab picked up off its tab bar and not yet docked.
  Its panel is drawn under the pointer as a ghost (`dock/ghost/<tab>`).
