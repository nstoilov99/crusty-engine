# Completed Tasks

Plans, close-outs, binding rulings and **deferred ledgers** of every finished
(or superseded) task, moved here verbatim from `ROADMAP.md`. The live plan and
status board are in [ROADMAP.md](ROADMAP.md).

The per-task plan documents (`VULKANO-<N>-<NAME>.md`) named below were
removed in 2026-11; the references to them are historical. To read one:
`git show 6b9e008:docs/roadmap/<file name>`.

Read a task's deferred ledger before starting work that touches the same area —
later tasks pick those items up.

| Section | Tasks |
|---|---|
| Phases 1–10 | 9–39.5, Refactor Checkpoints #1–#5 |
| Phase M | M0–M10, Networked Co-op Slice milestone, Refactor Checkpoint #6, 39.8 |
| Phase 11 (done part) | 40, 41, 41.5, 41.6, 41.7, 45-A |
| Milestones M11–M20 | M11.1 |
| Superseded | Single-Player Vertical Slice milestone, Task 59 |

---

## Phase 1: Core 3D Foundation (Tasks 9-11)

### Task 9: 3D Rendering Basics
**Status:** ✅ Complete
**Duration:** ~1 week
**Prerequisites:** Tasks 1-8

**What you'll learn:**
- 3D mesh representation (vertices, indices, normals)
- Perspective camera vs orthographic
- Depth buffer and Z-testing
- Model-View-Projection (MVP) matrices
- 3D vertex shaders
- Basic 3D primitive rendering (cubes, planes)

**Why now:**
- You already have rendering pipeline (Vulkan works)
- Camera system exists (just needs perspective mode)
- Transforms work for 3D (4x4 matrices)
- Get to 3D quickly (main goal)

**Key concepts:**
- Converting 2D renderer to support 3D
- Depth testing configuration
- 3D coordinate spaces (local, world, view, clip)

---

### Task 10: GLTF Models and 3D Asset Loading
**Status:** ✅ Complete
**Duration:** ~1 week
**Prerequisites:** Task 9

**What you'll learn:**
- GLTF file format structure
- Loading meshes with `gltf` crate
- Texture mapping in 3D (UV coordinates)
- Mesh instancing (batching for 3D)
- Managing multiple 3D models

**Why now:**
- Cubes are boring - need real models
- Understand asset complexity before building asset system
- Foundation for asset management (Task 14)

**Key concepts:**
- Vertex buffer layouts for complex meshes
- Material data from GLTF
- Transform hierarchies in models

---

### Task 11: Basic Lighting and Materials
**Status:** ✅ Complete
**Duration:** ~1 week
**Prerequisites:** Task 10

**What you'll learn:**
- Directional lights (sun)
- Diffuse lighting (Lambert)
- Specular highlights (Blinn-Phong)
- Normal mapping basics
- Light uniforms vs push constants
- Material system (metallic, roughness)

**Why now:**
- Make 3D look good (not flat)
- Foundation for PBR rendering
- Learn lighting concepts incrementally

**Key concepts:**
- Light calculations in fragment shader
- Normal transformation
- Ambient + diffuse + specular formula
- Lighting uniform buffers

---

## 🔄 Refactor Checkpoint #1

**After Task 11** - Reorganize codebase now that 2D and 3D coexist

**See:** [VULKANO-11.5-REFACTOR-CHECKPOINT-01.md](VULKANO-11.5-REFACTOR-CHECKPOINT-01.md)

### Goals:
- Separate 2D and 3D rendering code
- Clean folder structure
- Delete unused/obsolete code
- Consolidate common rendering logic

### Folder Structure:
```
src/
├── engine/
│   ├── core/                 # Vulkan, device, swapchain, context
│   ├── rendering/
│   │   ├── 2d/              # Sprite batch, 2D-specific pipelines
│   │   ├── 3d/              # Mesh batch, 3D-specific pipelines
│   │   ├── common/          # Shared renderer, pipeline utilities
│   │   └── shaders/         # All shader modules organized
│   ├── scene/               # Scene, entity, components
│   ├── camera/              # Camera2D and Camera3D
│   ├── input/               # Input manager
│   └── mod.rs
├── game/                     # Game-specific code (separate from engine)
│   └── main.rs
└── assets/                   # Textures, models, data files
```

### Code Cleanup:
- ❌ Delete `render()` - old single-sprite renderer
- ❌ Delete `render_sprite()` - non-batched version
- ❌ Delete test/demo code in main.rs
- ❌ Remove unused shaders (vs, fs, textured_vs if fully replaced)
- ✅ Keep: `render_sprite_batch()`, `render_mesh_batch()`

### Update All Tasks:
- Update Tasks 1-11 with new folder paths
- Fix import statements in examples
- Add migration guide for existing code

**Duration:** 4-6 hours

---

## Phase 2: Engine Systems (Tasks 12-16)

### Task 12: PBR and Advanced Materials
**Status:** ✅ Complete
**Duration:** ~2 weeks
**Prerequisites:** Task 11, Refactor #1

**What you'll learn:**
- Physically Based Rendering (PBR) theory
- Cook-Torrance BRDF implementation
- Tangent-space normal mapping
- Metallic-roughness workflow
- Multiple texture maps (albedo, normal, metallic-roughness, AO)
- GLTF material extraction

**Why now:**
- Industry standard rendering
- Make materials look realistic
- Foundation for advanced rendering

**Key concepts:**
- Energy conservation and Fresnel effect
- GGX distribution, Smith geometry, Schlick Fresnel
- Tangent vector calculation
- TBN matrix for normal mapping

---

### Task 13: Shadow Mapping
**Status:** ✅ Complete
**Duration:** ~1.5 weeks
**Prerequisites:** Task 12

**What you'll learn:**
- Shadow mapping fundamentals
- Directional light shadows (shadow maps)
- Point light shadows (cubemap shadows)
- Shadow map framebuffers and depth textures
- Percentage-closer filtering (PCF)
- Shadow bias and peter-panning
- Cascaded shadow maps (CSM) basics

**Why now:**
- Natural progression from lighting
- Shadows make scenes look realistic
- Required for believable 3D environments

**Key concepts:**
- Rendering from light's perspective
- Depth comparison in shaders
- Multi-pass rendering (shadow pass + main pass)
- Shadow acne and solutions

---

### Task 14: Asset Management System
**Status:** ✅ Complete
**Duration:** ~1.5 weeks
**Prerequisites:** Task 13

**What you'll learn:**
- Centralized resource loading (textures, models, audio)
- Resource caching and reuse (prevent duplicate loads)
- Asset handles and lifetimes
- Hot-reloading assets without restart
- Asset metadata and dependency tracking

**Why now:**
- You've manually loaded textures/models - felt the pain
- 3D models make caching critical (large files)
- Foundation for editor asset browser

**Key concepts:**
- `AssetManager<T>` generic system
- Handle-based resource access
- Reference counting vs ownership
- File watching for hot-reload

**Technologies:**
- `notify` crate for file watching
- `parking_lot` for thread-safe caching
- Custom `Handle<T>` type

---

### Task 15: Entity Component System (ECS)
**Status:** ✅ Complete
**Duration:** ~2 weeks
**Prerequisites:** Task 14

**What you'll learn:**
- ECS architecture (Entity, Component, System)
- Component storage strategies (SoA vs AoA)
- System scheduling and dependencies
- Entity queries and iteration
- Archetype-based storage

**Why now:**
- Current scene system is ad-hoc and limited
- 3D scenes get complex fast (many entities)
- Industry standard architecture
- Foundation for editor and serialization

**Key concepts:**
- Using `hecs` or `bevy_ecs` (don't roll your own)
- Migration from current `Scene` system
- Query patterns and filters
- System execution order

**Refactoring required:**
- Replace `Scene` with `World`
- Convert components to ECS components
- Rewrite rendering to use queries

---

### Task 16: Scene Serialization and Prefabs
**Status:** ✅ Complete
**Duration:** ~1 week
**Prerequisites:** Task 15

**What you'll learn:**
- Serialize/deserialize ECS world to RON/JSON
- Component reflection and registration
- Scene file format design
- Prefab system (reusable entity templates)
- Scene loading pipeline

**Why now:**
- Can't have editor without save/load
- Data-driven content starts here
- No more hardcoding entities in main.rs

**Key concepts:**
- `serde` for serialization
- Component registration macro
- Entity references in serialized data
- Prefab instantiation

**Technologies:**
- RON (Rusty Object Notation) for human-readable scenes
- `serde` and `typetag` for polymorphic components

---

## Phase 3: Advanced Rendering (Tasks 17-18)

### Task 17: Deferred Rendering Pipeline
**Status:** ✅ Complete
**Duration:** ~1.5 weeks
**Prerequisites:** Task 16, Refactor #2

**What you'll learn:**
- Deferred vs forward rendering
- G-buffer setup (position, normal, albedo, etc.)
- Light accumulation pass
- Handling many lights efficiently
- SSAO (Screen-Space Ambient Occlusion)

**Why now:**
- Forward rendering struggles with many lights
- Foundation for advanced effects
- Industry standard for complex scenes

**Key concepts:**
- Multiple render targets (MRT)
- G-buffer layout optimization
- Light volume rendering
- Transparency handling (forward + deferred hybrid)

---

### Task 18: Immediate Mode GUI (egui) Integration
**Status:** ✅ Complete
**Duration:** ~1 week
**Prerequisites:** Task 17

**What you'll learn:**
- Integrate egui into engine
- Render egui alongside 3D scene
- Basic windows, panels, buttons
- Custom Vulkan renderer for egui
- Texture upload with partial updates

**Why now:**
- Foundation for all editor UI
- Debug tools immediately useful
- Immediate mode is perfect for tools

**Key concepts:**
- Separate render pass for UI
- Command buffer chaining
- Modern egui API (not deprecated methods)

**Technologies:**
- `egui` crate
- `egui-winit` integration
- Custom Vulkan renderer for Vulkano 0.34

---

### Task 18.5: egui Input Handling
**Status:** ✅ Complete
**Duration:** ~1 day
**Prerequisites:** Task 18

**What you'll learn:**
- Full input handling for egui
- Mouse, keyboard, and scroll events
- Input consumption flags
- Dual-tracking with InputManager
- Modifier key handling

**Why now:**
- Make GUI interactive (not display-only)
- Prevent input conflicts between GUI and game
- Essential for editor functionality

**Key concepts:**
- Event collection vs processing
- `wants_keyboard` and `wants_pointer` flags
- Winit to egui event conversion
- Clean separation of GUI and game input

---

## Phase 4: Editor Development (Tasks 19-22)

### Task 19: Physics System Integration
**Status:** ✅ Complete (Rapier 3D 0.25 integrated)
**Duration:** ~1.5 weeks
**Prerequisites:** Task 18.5

**What you'll learn:**
- Integrate Rapier 3D physics engine
- Rigidbodies and colliders as ECS components
- Physics simulation step
- Raycasting and shape queries
- Physics debug visualization
- Collision events and callbacks

**Why now:**
- Most 3D games need physics
- Don't reinvent the wheel (use Rapier)
- Needed for gameplay before editor

**Key concepts:**
- Syncing physics world with ECS world
- Transform synchronization
- Collision layers and filtering
- Performance considerations

**Technologies:**
- `rapier3d` physics engine
- ECS integration patterns

---

## 🔄 Refactor Checkpoint #2

**After Task 19** - Performance and architecture review

### Goals:
- Profile and optimize hot paths
- Clean up deprecated systems
- Consolidate duplicate code
- Review ECS + Asset architecture

### Performance Pass:
```bash
cargo install cargo-flamegraph
cargo flamegraph
```

**Actions:**
- Identify CPU bottlenecks (flamegraph)
- GPU profiling with RenderDoc
- Optimize hot rendering paths
- Memory allocation analysis

### Code Quality:
- Remove any remaining deprecated code
- Extract common patterns into utilities
- Add inline documentation
- Run `cargo clippy` and fix warnings

### Architecture Review:
- Is ECS working well? Pain points?
- Asset manager efficient? Memory leaks?
- Scene graph vs flat ECS trade-offs

**Duration:** 8-12 hours

---

### Task 20: Scene Hierarchy Editor
**Status:** ✅ Complete
**Duration:** ~1 week
**Prerequisites:** Task 19

**What you'll learn:**
- Entity list view (tree structure)
- Add/remove entities at runtime
- Entity selection and highlighting
- Parent-child relationships (scene graph)
- Entity search and filtering

**Why now:**
- Core editor feature
- Navigate and manage scene contents
- Visual feedback for ECS data

**Key concepts:**
- Tree UI with egui
- Entity selection state
- Visual highlighting in viewport
- Drag-and-drop hierarchy reordering

---

### Task 21: Inspector and Property Editing
**Status:** ✅ Complete
**Duration:** ~1.5 weeks
**Prerequisites:** Task 20

**What you'll learn:**
- Component reflection to UI
- Edit transforms, meshes, materials live
- Undo/redo system
- Property validation and constraints
- Custom component editors

**Why now:**
- The "meat" of an editor
- Tweak anything without code
- Immediate visual feedback

**Key concepts:**
- Component trait for editor UI
- Command pattern for undo/redo
- Property change detection
- Type-safe property editing

---

### Task 22: Viewport and Gizmos
**Status:** ✅ Complete (transform-gizmo fork, Z-up)
**Duration:** ~1.5 weeks
**Prerequisites:** Task 21

**What you'll learn:**
- Separate editor camera from game camera
- Translate/rotate/scale gizmos (Unity-style)
- Grid rendering and snapping
- Multi-viewport support
- Object picking (mouse selection in 3D)

**Why now:**
- Visual editing is crucial
- Drag entities instead of typing coordinates
- Professional editor feel

**Key concepts:**
- Ray casting for object picking
- Gizmo rendering and interaction
- Camera controls (orbit, pan, zoom)
- Snapping and grid alignment

---

## Phase 5: Editor Polish (Tasks 23-25)

### Task 23: Asset Browser and Management UI
**Status:** ✅ Complete (asset_browser panel + thumbnails)
**Duration:** ~1.5 weeks
**Prerequisites:** Task 22

**What you'll learn:**
- Visual asset browser (thumbnails)
- Drag-and-drop assets into scene
- Asset import pipeline UI
- Metadata editing
- Asset tagging and search

**Why now:**
- Professional workflow
- See your assets visually
- Easier than typing file paths

**Key concepts:**
- Thumbnail generation
- File system watching UI
- Drag-and-drop from browser to viewport
- Asset preview rendering

---

### Task 24: Play Mode vs Edit Mode
**Status:** ✅ Complete
**Duration:** ~1.5-2 weeks
**Prerequisites:** Task 23.5 (Advanced ECS Architecture)

**See:** [VULKANO-24-PLAY-MODE.md](VULKANO-24-PLAY-MODE.md)

**What you'll learn:**
- Play/Pause/Stop state machine with snapshot/restore
- EntityGuid for persistent entity identity across save/load
- In-memory scene snapshot using existing RON serialization
- GUID-based selection restore after play mode exit
- Run criteria gating (RunIfPlaying, RunIfEditing, RunIfNotPaused)
- Physics world rebuild on snapshot restore
- Transition hooks (clear events/commands/ticks across mode changes)

**Why now:**
- Test without leaving editor
- Critical for iteration speed
- Industry standard workflow (Unity/Unreal Play-in-Editor)
- EntityGuid needed for future networking, prefab instances, undo/redo

**Key concepts:**
- Scene state snapshot to in-memory RON string
- State machine: Edit ↔ Playing ↔ Paused
- EntityGuid component (uuid::Uuid) for persistent identity
- GUID → Entity mapping for selection/hierarchy restore
- PlayModeManager orchestrates all transitions
- Clean transition: flush commands, clear events, rebuild physics

---

### Task 25: Build Pipeline and Export (Windows)
**Status:** ✅ Complete
**Duration:** ~1-1.5 weeks
**Prerequisites:** Task 24

**See:** [VULKANO-25-BUILD-PIPELINE.md](VULKANO-25-BUILD-PIPELINE.md)

**What you'll learn:**
- Feature-flag the editor so it compiles out entirely (`#[cfg(feature = "editor")]`)
- Standalone game binary that loads a scene and runs without editor UI
- Standalone render path (deferred pipeline direct to swapchain, no viewport texture)
- Content path resolution (relative to executable, not CWD)
- Export scripts for Windows (PowerShell + Bash)
- Cargo shipping profile (strip, LTO, codegen-units=1, panic=abort)
- Game camera entity vs editor fly camera

**Why now:**
- Ship your game as a standalone executable
- Editor code shouldn't exist in shipped builds
- Validates clean engine/editor separation
- Final step for complete engine workflow

**Key concepts:**
- Cargo feature flags (`editor` feature gates egui, panels, gizmos)
- Conditional compilation (`#[cfg(feature = "editor")]` on struct fields and modules)
- Two render paths: editor (viewport texture + egui) vs standalone (direct to swapchain)
- Content bundling: loose files next to exe (no asset packing yet)
- Build profiles: dev, release, shipping

---

## 🔄 Refactor Checkpoint #3: Performance & Polish
**Status:** ✅ Complete
**Duration:** ~1-2 weeks

**See:** [VULKANO-25.5-REFACTOR-CHECKPOINT-3.md](VULKANO-25.5-REFACTOR-CHECKPOINT-3.md)

**Focus areas:**

### Critical CPU Performance:
- Remove synchronous GPU texture upload blocking (gui/renderer.rs `.wait(None)`)
- Cache world transforms (transform propagation system instead of per-frame hierarchy traversal)
- Engine is CPU-bound: Ryzen 9950x + 1050 Ti gets 5x more FPS than RTX 5080 + 3900x

### Editor UI Optimization:
- Hierarchy panel virtualization (currently O(n) every frame for all entities)
- Console message count caching + cap unbounded growth
- Inspector component existence caching
- String allocation reduction in hot paths (~150+ format!/clone() in per-frame code)

### Macro-Driven Code Reduction:
- `component_inspector!` macro (~750 lines removed from inspector panel)
- Pipeline creation macro (~400 lines across 8+ pipeline files)
- Console command registration macro
- GLM serde helpers

### Code Quality:
- `unwrap()` audit in production code
- Profile macro coverage on all render/system/asset functions
- System independence audit (prep for Task 27 multi-threading)
- Feature flag cleanliness verification

### Documentation:
- Update ARCHITECTURE.md with CoreApp/EditorApp, RenderTarget
- Add performance/profiling section to KNOWLEDGE.md
- Update roadmap status

---

## Phase 6: Measure, Fix, Prove (Tasks 26-29)

### Task 26: Performance Profiling & Baselines
**Status:** ✅ Complete
**Duration:** ~1 week
**Prerequisites:** Refactor Checkpoint #3

**What you'll build:**
- Repeatable CPU/GPU benchmarking pipeline
- Standardized stress-test scene (500+ entities, multiple lights, shadows)
- Frame-time budgets and memory targets
- Baseline measurements that all future tasks are compared against

**What you'll learn:**
- GPU profiling with RenderDoc (capture, analyze draw calls, identify overdraw)
- CPU profiling with flamegraphs (identify hot functions, allocation pressure)
- Tracy integration for frame-level timeline analysis
- Memory profiling and leak detection patterns
- How to build reproducible benchmark scenes

**Why now:**
- Measure before optimizing — you can't improve what you can't measure
- Establish baselines before threading and new systems add complexity
- Identify whether the engine is CPU-bound or GPU-bound (Refactor #3 suggests CPU-bound)
- Learn profiling tools that will be used throughout the rest of the roadmap

**Key concepts:**
- RenderDoc GPU capture and draw call analysis
- `cargo-flamegraph` for CPU hot-path identification
- Tracy frame timeline and zone profiling
- Performance regression detection
- Budget allocation: how much time each system gets per frame

**Technologies:**
- `cargo-flamegraph` for CPU profiling
- RenderDoc for GPU profiling
- `tracy-client` (already integrated) for timeline profiling
- `puffin` (already integrated) for in-engine profiling UI

---

### Task 27: Performance Optimization & Frustum Culling
**Status:** ✅ Complete (frustum culling in render path)
**Duration:** ~1.5 weeks
**Prerequisites:** Task 26

**What you'll build:**
- Transform propagation system (cached world matrices, dirty flags)
- CPU-side frustum culling (your `math/frustum.rs` already exists — wire it up)
- Async GPU texture uploads (remove blocking `.wait(None)` in gui/renderer.rs)
- String allocation reduction in hot paths (~150+ format!/clone() identified in Refactor #3)
- Draw call batching improvements

**What you'll learn:**
- Transform hierarchy caching strategies (dirty flag propagation vs full BFS)
- Frustum extraction from view-projection matrix
- AABB-frustum intersection testing
- How to identify and eliminate per-frame allocations
- Batch sorting strategies (by material, by mesh, by distance)

**Why now:**
- Act on concrete findings from Task 26 profiling
- Transform caching eliminates redundant per-frame hierarchy traversal
- Frustum culling prevents submitting invisible geometry for every subsequent task
- These are foundational optimizations that benefit all future rendering work

**Key concepts:**
- Frustum planes extraction from MVP matrix
- AABB vs frustum culling (cheap, effective for most cases)
- Cache-friendly iteration patterns
- Avoiding allocations in hot loops (reuse buffers, pre-allocate)

---

### Task 28: Automated Testing & CI Pipeline
**Status:** ✅ Complete (`.github/workflows/ci.yml`)
**Duration:** ~1 week
**Prerequisites:** Task 27

**What you'll build:**
- ECS unit test suite: spawn, despawn, query, hierarchy operations, component add/remove
- Serialization round-trip tests: save scene to RON → load back → compare equality
- Physics synchronization tests: ECS transform ↔ Rapier body consistency
- Play-mode snapshot/restore verification: enter play → modify scene → stop → verify original state restored
- Scene smoke test: create a scene programmatically, render one frame, assert no crash
- CI pipeline: `cargo build --features editor && cargo build && cargo test` on every push
- `cargo clippy` enforcement in CI

**What you'll learn:**
- Testing strategies for game engines (deterministic vs non-deterministic systems)
- Round-trip serialization testing patterns
- Headless rendering for CI (or skipping GPU tests gracefully)
- GitHub Actions or similar CI configuration for Rust projects
- How to test ECS systems in isolation

**Why now:**
- Safety net before threading (Task 32), animation (Task 30), and audio (Task 31) add complexity
- Serialization bugs are brutal to diagnose without round-trip tests
- CI catches broken builds before they accumulate — every task after this benefits
- Play-mode snapshot/restore is fragile and needs automated verification

**Key concepts:**
- `#[cfg(test)]` module organization
- Mocking strategies for systems that need Vulkan context
- Deterministic test scenes (fixed seed, fixed entity layout)
- CI pipeline design for Rust projects

---

### Task 29: Debug Draw System
**Status:** ✅ Complete (`engine/src/engine/debug_draw/`)
**Duration:** ~3-4 days
**Prerequisites:** Task 27

**What you'll build:**
- Immediate-mode debug drawing API: `debug_draw.line()`, `debug_draw.sphere()`, `debug_draw.box()`, `debug_draw.arrow()`, `debug_draw.text_3d()`
- Depth-tested mode (occluded by scene geometry) and overlay mode (always visible)
- Automatic per-frame clearing
- Color and lifetime parameters (persistent lines for multi-frame visualization)
- Works in both editor and runtime debug builds (`#[cfg(debug_assertions)]`)
- Efficient batched line rendering (single draw call for all debug lines)

**What you'll learn:**
- Line rendering pipeline (line list primitive topology)
- Sphere/box wireframe generation from primitives
- Billboard text rendering in 3D space
- Conditional compilation for debug-only features
- How to design an API that's pleasant to use in every subsystem

**Why now:**
- Every subsequent task benefits: frustum bounds (27), physics shapes (existing), animation bones (30), audio ranges (31), culling results (39), particle emitters (38), terrain chunks (46), navmesh (56), network entity states (59)
- Small investment (~3 days), permanent payoff
- Debugging 3D systems without visualization is painfully slow

**Key concepts:**
- Immediate-mode API design (no retained state, no handles)
- Batched line rendering with a single vertex buffer
- Debug rendering as a separate render pass (after main scene, before UI)

---

### Task 29.5: Multi-Format Model Import (FBX + OBJ)
**Status:** ✅ Complete (ufbx 0.10, tobj 4.0)
**Duration:** ~3-4 days
**Prerequisites:** Task 29

**What you'll build:**
- FBX import via `ufbx` crate (single C file compiled via `cc`, no CMake/system libs)
- OBJ import via `tobj` crate (pure Rust, lightweight)
- Per-format adapter layer: ufbx scene / tobj output → existing `LoadedMesh` pipeline
- FBX bone and animation data extraction (skeleton hierarchy, keyframes, bind poses) for Task 30
- Import-time coordinate system handling (ufbx handles FBX axis conversion automatically)
- Asset browser integration: preview and import for FBX and OBJ files
- glTF/GLB continues using the existing `gltf` crate directly (no change to current path)

**What you'll learn:**
- ufbx scene graph (meshes, materials, bones, skin deformers, animation stacks)
- FBX coordinate system and unit scale conventions (handled by ufbx `target_axes`)
- OBJ/MTL parsing and material mapping
- Bridging format-specific mesh/material data into an existing asset pipeline
- Splitting a monolithic loader into a format-dispatch architecture

**Why now:**
- FBX is the de facto exchange format for game characters (Mixamo, Unreal exports, Maya, 3ds Max)
- OBJ is ubiquitous for simple static meshes and kitbash assets
- Task 30 (Skeletal Animation) benefits immediately — animated FBX characters work from day one
- The asset browser already lists `.fbx` and `.obj` as recognized types but loading silently fails
- FBX + OBJ + existing glTF covers ~95% of game assets in practice
- Minimal C footprint — ufbx is a single 27K SLoC C file, not a C++ build system

**Key concepts:**
- Format-specific adapters (not a universal importer): each format has a thin conversion layer into `LoadedMesh`
- ufbx handles FBX complexity (pre-rotation, pivot points, axis conversion, unit scaling)
- glTF fast path preserved (existing `gltf` crate, no overhead added)
- Coordinate normalization at import time, not runtime

**Technologies:**
- `ufbx` crate (single C file FBX loader, compiled via `cc` — used by Bevy)
- `tobj` crate (pure Rust OBJ/MTL parser)
- Existing `model_loader.rs` pipeline split into format-specific adapters
- Existing `asset_type.rs` already recognizes FBX/OBJ extensions

---

### Task 29.5c: 3D Rendered Asset Thumbnails
**Status:** ✅ Complete (`asset_browser/thumbnail_renderer.rs`)
**Duration:** ~1-2 days
**Prerequisites:** Task 29.5a

**What you'll build:**
- Offscreen Vulkan render pass for generating asset thumbnails (independent of swapchain)
- Camera auto-framing using LoadedMesh bounding sphere (fits any model automatically)
- Simplified forward render (albedo + basic lighting — no full deferred pipeline needed)
- Pixel readback from GPU framebuffer to CPU image for egui thumbnail display
- Replaces current texture-extraction hack with actual 3D renders (like Unreal/Unity/Godot)
- Works for all model formats equally (glTF, FBX, OBJ)
- Foundation for skeleton wireframe and animation pose previews (after Task 30)

**What you'll learn:**
- Offscreen Vulkan rendering (framebuffer creation without swapchain)
- GPU → CPU pixel readback patterns
- Camera auto-framing from bounding geometry
- Simplified forward shading pass

**Why now:**
- Current thumbnail system extracts first embedded texture (glTF-only, not representative)
- 3D rendered thumbnails are the industry standard (Unreal, Unity, Godot, Blender)
- All model formats benefit equally — no per-format thumbnail logic needed
- LoadedMesh bounding sphere data is already available from the loader pipeline
- Sets up skeleton/animation preview thumbnails for Task 30

**Key concepts:**
- Small offscreen framebuffer (128x128 or 256x256)
- Fixed camera angle with auto-framing (orbit position based on bounding sphere radius)
- Forward pass with basic directional light (not full deferred — thumbnails don't need GBuffer)
- Async-friendly: thumbnail render can happen on background thread with dedicated Vulkan resources

**Technologies:**
- Vulkano offscreen framebuffer + render pass
- Existing Vertex3D / PBR vertex shader (simplified fragment shader for thumbnails)
- Existing bounding sphere computation from LoadedMesh

---

## Phase 7: Core Gameplay Systems (Tasks 30-31)

### Task 30: Skeletal Animation & Multi-Format Playback
**Status:** ✅ Complete (skeletal animation + GPU skinning)
**Duration:** ~2 weeks
**Prerequisites:** Task 29, Task 29.5

**What you'll build:**
- Bone/joint hierarchy loading from glTF and FBX files (via Task 29.5's format adapters)
- GPU skinning in the vertex shader (bone matrices as uniform buffer)
- Animation clip playback with timeline scrubbing in the editor
- Basic crossfade blending between two clips (walk → run transition)
- Bone debug visualization using Task 29's debug draw (wireframe skeleton overlay)
- Animation clip asset type integrated with asset browser
- FBX animation import: Mixamo characters and animation packs load directly

**What you'll learn:**
- Skeletal animation fundamentals (bind pose, inverse bind matrices, joint transforms)
- GPU skinning: vertex shader bone matrix palette, per-vertex bone weights/indices
- glTF and FBX animation data structures (channels, samplers, interpolation modes)
- Animation blending math (quaternion slerp, position lerp, weight blending)
- Skinned mesh rendering pipeline modifications
- Handling format differences between glTF and FBX bone hierarchies

**Why now:**
- Biggest missing feature for making actual games — characters can't move without this
- Stress-tests the asset pipeline (animations are complex multi-part assets)
- Foundation for animation state machines (Task 41)
- glTF already loaded by the engine — animation data is there, just not used
- FBX support from Task 29.5 means Mixamo and game-store assets work out of the box

**Key concepts:**
- Bone matrix palette uploaded as uniform buffer
- Vertex attributes: bone indices (ivec4) + bone weights (vec4)
- Animation sampling: keyframe interpolation (step, linear, cubic spline)
- Skeleton hierarchy traversal for computing world-space bone matrices
- Skinning equation: `finalPos = sum(weight[i] * boneMatrix[i] * vertexPos)`
- Format-agnostic skeleton: glTF and FBX bones normalized to same internal representation

**Technologies:**
- `gltf` crate (already used — animation accessor support)
- `ufbx` (FBX animation/bone data via Task 29.5's format adapter)
- Modified PBR vertex shader for skinning
- Uniform buffer for bone matrix palette

---

### Task 31: Audio System (Kira)
**Status:** ✅ Complete (kira 0.12)
**Duration:** ~1.5 weeks
**Prerequisites:** Task 30

**What you'll build:**
- Kira audio engine integration
- 3D spatial audio with listener (camera) and emitter (entity) ECS components
- `AudioListener` component (attached to camera entity)
- `AudioEmitter` component (position, attenuation curve, max distance)
- Music track playback with crossfade between tracks
- Sound effect playback (one-shot and looping)
- Volume buses: master, music, SFX, ambient (hierarchical mixing)
- Fade in/out and crossfade transitions
- Asset pipeline integration: audio files (.wav, .ogg, .mp3) in asset browser with preview playback
- Audio debug visualization: emitter range spheres using debug draw

**What you'll learn:**
- Real-time audio engine architecture
- 3D spatial audio math (distance attenuation, panning)
- Audio bus/mixer architecture (hierarchical volume control)
- Streaming vs pre-loaded audio trade-offs
- Audio asset management (format support, caching, memory)

**Why now:**
- Audio is the single most impactful "game feel" feature after animation
- Self-contained system with clean ECS integration
- Kira is pure Rust, actively maintained, and designed for games
- A scene with spatial audio feels alive; without it, nothing does

**Key concepts:**
- Distance-based attenuation models (linear, inverse, exponential)
- Listener-relative positioning for stereo panning
- Audio bus hierarchy (SFX bus → master bus)
- Streaming large audio files vs loading small SFX into memory
- Audio component lifecycle (play on spawn, stop on despawn)

**Technologies:**
- `kira` crate for audio engine
- `.wav`, `.ogg`, `.mp3` format support
- ECS integration via `AudioEmitter` and `AudioListener` components

---

## 🔄 Refactor Checkpoint #4: System Independence Audit
**Status:** ✅ Complete
**Duration:** ~3-5 days

**Goals:**
- Audit all systems for shared mutable state — identify any system that directly mutates another system's data
- Verify command buffers are the sole mutation path for structural ECS changes
- Ensure no system holds references across frame boundaries
- Map read/write access patterns for every system (preparation for Task 32)
- Full test suite pass (Task 28)
- Profile against Task 26 baselines to measure cumulative gains from Tasks 27-31

**Why now:**
- Task 32 (System Access Declarations) formalizes what this audit discovers
- Animation and audio just added new systems with their own access patterns
- Threading readiness starts here — hidden shared state becomes race conditions later

---

## Phase 8: Architecture & Boundaries (Tasks 32-34)

### Task 32: System Access Declarations & Scheduler Skeleton
**Status:** ✅ Complete (`ecs/access.rs`, sequential scheduler)
**Duration:** ~1 week
**Prerequisites:** Refactor Checkpoint #4

**What you'll build:**
- System access declaration API: every system declares what components/resources it reads and writes
- Sequential scheduler that validates declarations at startup — errors loudly on conflicts
- Compile-time or init-time verification that no two systems in the same stage write to the same component without synchronization
- No actual threading — this is the contract, not the execution
- Migration of all existing systems to declare their access patterns

**What you'll learn:**
- System access modeling (read sets, write sets, exclusive access)
- Scheduling algorithms (topological sort based on dependencies)
- How Bevy-style SystemParam declarations work conceptually
- Conflict detection strategies
- How to design an API that's easy to use but impossible to misuse

**Why now:**
- Every system written after this point is forced to declare its access patterns
- This is the single most important architectural decision for threading — getting it wrong means a massive retrofit at Task 58
- Refactor #4 just mapped all the access patterns — formalize them now while the knowledge is fresh
- The scripting API (Task 34) and node graph execution (Task 45) depend on this contract

**Key concepts:**
- Read/write access sets per system
- Stage-based scheduling (existing: First → PreUpdate → Update → PostUpdate → Last)
- Conflict detection: two systems writing the same component type in the same stage = error
- Exclusive access: some systems need sole access to the world (scene loading, snapshot/restore)

**Architecture:**
```rust
// Every system declares its access
schedule.add_system(
    FunctionSystem::new("movement", movement_system)
        .reads::<Transform>()
        .reads::<Velocity>()
        .writes::<Transform>(),
    Stage::Update,
);

// Scheduler validates at startup:
// "movement" and "physics_sync" both write Transform
// → ERROR if in same stage without ordering constraint
```

---

### Task 33: Input Action System & Gamepad
**Status:** ✅ Complete (input actions + gilrs 0.11)
**Duration:** ~1.5 weeks
**Prerequisites:** Task 32

**What you'll build:**
- Action-based input mapping: logical actions ("Jump", "Move", "Attack") mapped to physical inputs
- Input contexts that stack: gameplay, UI, vehicle, swimming — only the top context receives input
- Gamepad support via `gilrs` crate (Xbox, PlayStation, generic controllers)
- Rebindable controls with serialization (save/load input mappings to RON)
- Dead zones, sensitivity curves, and input smoothing for analog sticks
- Editor panel for authoring input maps (visual binding editor)
- Action types: button (pressed/released), axis (analog -1..1), axis2D (stick vector)
- Modifier support (Ctrl+Click, Shift+Move)

**What you'll learn:**
- Input abstraction layers (physical → logical mapping)
- Context-based input routing (modal input handling)
- Gamepad API and platform differences
- Input serialization for user preferences
- Dead zone and response curve math

**Why now:**
- Scripting (Task 34), animation state machines (Task 41), and AI (Task 56) all need to consume input
- Building them against raw `is_key_pressed(Key::W)` means rewriting when actions arrive
- Gamepad support requires action abstraction — raw key checks can't represent analog input
- Written against Task 32's access declarations from day one

**Key concepts:**
- `InputAction` enum: Button, Axis, Axis2D
- `InputContext` with priority stacking (UI context blocks gameplay context)
- `InputMapping`: serializable binding from action to physical input(s)
- Multiple bindings per action (keyboard + gamepad simultaneously)
- Input consumption: once an action is consumed by a context, lower contexts don't see it

**Technologies:**
- `gilrs` crate for gamepad input
- Existing `winit` for keyboard/mouse (already integrated)
- RON serialization for input map persistence

---

### Task 34: Game Logic Architecture & Crate Boundaries
**Status:** ✅ Complete (engine / game_shared / game_client split)
**Duration:** ~1-1.5 weeks
**Prerequisites:** Task 33

**What you'll build:**
- `game_shared` crate: shared types, commands, validation rules, data definitions (used by both client and future server)
- `game_client` crate: client-side gameplay systems, presentation logic, engine integration
- Clean trait-based API boundary between engine and gameplay (`GamePlugin` trait or similar)
- Command/event interface that all authoring systems (visual scripting, node graphs) use to interact with the engine
- Crate dependency graph optimized for incremental compilation
- Optional: dynamic library hot-reload for `game_client` during development (dylib + `libloading`)

**What you'll learn:**
- Rust workspace and crate boundary design
- Trait-based plugin architectures
- Command pattern as a universal execution interface
- Incremental compilation optimization through crate splitting
- Hot-reload strategies on Windows (dylib challenges: file locking, PDB)

**Why now:**
- Every system after this builds against the crate boundary — visual scripting issues commands through this interface, SpacetimeDB consumes `game_shared` types
- Clean separation prevents gameplay code from taking hidden dependencies on engine internals
- Incremental compile times improve immediately (game logic changes don't recompile the renderer)
- The command/event interface defined here is what makes networking transparent to gameplay code later

**Key concepts:**
- `game_shared`: pure data, no engine dependencies, compiles independently
- `game_client`: depends on engine + game_shared, contains presentation and client-side prediction
- Future `game_server_stdb`: depends on game_shared + SpacetimeDB, no engine dependency
- All gameplay mutations go through commands — never raw world access from gameplay code

**Architecture:**
```
engine/          → Rendering, ECS, physics, audio, editor (library)
game_shared/     → Types, commands, rules, validation (pure Rust, no engine deps)
game_client/     → Client gameplay, presentation, engine integration
game_server_stdb/ → (Future Task 59) SpacetimeDB reducers, authority
```

---

## Phase 9: Rendering Architecture (Tasks 35-36)

### Task 35: Render Graph / Frame Graph
**Status:** ✅ Complete (7/7 tests pass)
**Duration:** ~1.5-2 weeks
**Prerequisites:** Task 34

**What you'll build:**
- Declarative render pass graph: passes declare input textures (read) and output textures (write)
- Automatic pass ordering based on data dependencies
- Automatic transient resource lifetime management (textures created and destroyed within a frame)
- Current hardcoded pipeline (shadow → G-buffer → lighting → compose → GUI) expressed as graph nodes
- API for adding/removing/reordering passes at runtime
- Pass culling: unused passes automatically skipped
- Resource aliasing: transient textures can share memory if lifetimes don't overlap

**What you'll learn:**
- Frame graph architecture (Frostbite-style render graph)
- Dependency-driven pass scheduling
- GPU resource lifetime management
- How modern engines decouple render features from the main loop
- Vulkan render pass and subpass dependencies

**Why now:**
- Post-processing (Task 37) needs to plug in as graph nodes, not hardcoded passes
- Compute passes for particles (Task 38) need explicit resource dependencies
- Render thread separation (Task 36) is cleaner when pass dependencies are explicit
- Every advanced rendering feature (SSAO, SSR, bloom) becomes a pluggable node instead of spaghetti

**Key concepts:**
- Pass = function + declared inputs + declared outputs
- Resource = texture or buffer with format, size, usage flags
- Graph compilation: topological sort passes, allocate transient resources, barrier insertion
- Imported resources: swapchain image, G-buffer textures (persistent across frames)
- Transient resources: bloom mip chain, SSAO noise (allocated per-frame, automatically freed)

---

### Task 36: Render Thread Separation
**Status:** ✅ Complete (FramePacket over bounded(2) channel)
**Duration:** ~1.5 weeks
**Prerequisites:** Task 35

**What you'll build:**
- Dedicated render thread that processes GPU command submission
- Double-buffered render data: game thread writes frame N+1 while render thread submits frame N
- Vulkan fence/semaphore pipelining for frame overlap
- Frame data snapshot: extract all render-relevant data (transforms, meshes, materials, lights) into a self-contained frame packet
- Thread-safe communication via channel (frame packets sent from game thread to render thread)

**What you'll learn:**
- Two-thread producer/consumer architecture
- Vulkan synchronization primitives (fences, semaphores, timeline semaphores)
- Frame-in-flight pattern (2-3 frames in pipeline simultaneously)
- Data snapshotting strategies (copy vs reference counting)
- Thread-safe resource management

**Why now:**
- Engine is CPU-bound (identified in Task 26, confirmed by Refactor #3 observation: 9950x + 1050Ti >> 5080 + 3900x)
- Render graph (Task 35) makes pass dependencies explicit, so the render thread knows exactly what to execute
- Game logic and render submission can overlap — immediate throughput gain
- Foundation for future parallel work (particles, animation evaluation)

**Conditional:** If Task 26-27 profiling shows the engine is GPU-bound, defer this task and focus on GPU optimization instead. Render thread only helps if CPU render submission is the bottleneck.

**Key concepts:**
- Frame packet: self-contained snapshot of everything needed to render one frame
- `mpsc::channel` or `crossbeam::channel` for frame packet delivery
- Vulkan fence per frame-in-flight (CPU waits for GPU to finish frame N-2 before reusing its resources)
- No shared mutable state between threads — frame packet is the only communication

**Technologies:**
- `std::thread` for render thread
- `crossbeam` channels for frame packet transfer
- Vulkan fences and semaphores for GPU synchronization

---

## Phase 10: Visual Quality (Tasks 37-39)

### Task 37: PBR Deferred Lighting, Shadows & Post-Processing
**Status:** ✅ Complete (deferred PBR, PCF shadows, bloom/SSAO/tonemapping)
**Duration:** ~2.5-3 weeks
**Prerequisites:** Task 35

**What you'll build:**

*Phase 1 — PBR Deferred Lighting (biggest visual impact, smallest effort):*
- Port Cook-Torrance BRDF from existing `pbr_fs.glsl` into deferred `lighting.frag`
- GGX normal distribution, Smith geometry, Schlick Fresnel — all already implemented in forward pipeline
- Use metallic, roughness, and AO already stored in G-buffer material texture
- Tone mapping (Reinhard + ACES filmic, selectable per-scene)
- Gamma correction (linear → sRGB)
- The G-buffer already contains everything needed — this is primarily a shader port

*Phase 2 — Directional Shadow Mapping:*
- Wire existing shadow infrastructure (`shadow.rs`, depth render pass) into the render graph as a shadow pass node
- Shadow map generation: render depth from directional light's perspective
- Add shadow map sampler (binding) to deferred lighting shader
- PCF soft shadows (3x3 kernel — already implemented in `pbr_fs.glsl`)
- Shadow bias and distance fade
- Single directional light shadow map (cascaded shadows in Task 48)

*Phase 3 — Post-Processing Stack:*
- HDR rendering pipeline (render to R16G16B16A16_SFLOAT, tone map to LDR at the end)
- Bloom: brightness threshold → progressive downsample → progressive upsample → composite
- SSAO from existing G-buffer data (position + normal textures already available)
- Exposure control: auto-exposure (luminance histogram) and manual override
- Vignette effect
- Each effect implemented as a render graph node (pluggable, toggleable, reorderable)
- Per-scene post-processing settings (override exposure, bloom intensity, etc.)

**What you'll learn:**
- Deferred PBR shading (adapting forward PBR math to G-buffer reads)
- Shadow map integration in a render graph (shadow pass → lighting pass dependency)
- HDR rendering workflow (linear-space rendering, tone mapping to display range)
- Bloom algorithm (dual Kawase or progressive Gaussian)
- SSAO implementation (hemisphere sampling, noise, blur)
- Luminance histogram for auto-exposure
- How post-processing chains compose in a render graph

**Why now:**
- Phase 1 alone transforms flat lighting into realistic material response — huge bang-for-buck
- Shadow mapping makes objects feel grounded in the scene (the "duck floating" problem)
- Post-processing (bloom + SSAO + tone mapping) is the final piece for professional visual quality
- All three phases build on existing code: PBR math in `pbr_fs.glsl`, shadow infra in `shadow.rs`, G-buffer data
- Render graph (Task 35) makes each effect a pluggable node — clean architecture

**Key concepts:**
- Cook-Torrance BRDF: D(GGX) * G(Smith) * F(Schlick) / (4 * NdotV * NdotL)
- Shadow mapping: render depth from light POV, sample in lighting pass with PCF
- Linear HDR → tone map → gamma correct → display
- Bloom: threshold → 6-level mip chain downsample → upsample with additive blending
- SSAO: sample hemisphere in tangent space, compare depth, blur result
- Auto-exposure: compute average luminance, smoothly adapt exposure over time

---

### Task 38: Particles & VFX (Inspector-Based)
**Status:** ✅ Complete (GPU compute particles)
**Duration:** ~1.5-2 weeks
**Prerequisites:** Task 37

**What you'll build:**
- Compute shader particle simulation (position, velocity, lifetime, size, color per particle)
- `ParticleEmitter` ECS component (emission rate, burst count, emission shape: point/sphere/cone/box)
- Particle forces: gravity, wind, turbulence noise, point attractors
- Billboard rendering with soft particles (depth-fade at intersections with scene geometry)
- Particle sorting for correct alpha blending (back-to-front relative to camera)
- Built-in presets: fire, smoke, sparks, dust
- Inspector-based authoring in the editor (all emitter properties editable as component fields)
- Particle debug visualization using debug draw (emission shape, force fields)

**What you'll learn:**
- Vulkan compute shaders for simulation
- GPU particle buffer management (ring buffer or dead/alive lists)
- Billboard rendering (camera-facing quads)
- Soft particle depth fade technique
- Alpha blending and sorting challenges

**Why now:**
- Particles make physics interactions, weapons, and environments feel polished
- Compute shaders learned here are reused for VFX graph (Task 51)
- Inspector-based authoring is sufficient for now — full node-based VFX graph comes at Task 51

**Note:** This task delivers inspector-based particle authoring. The full node-based VFX graph (Niagara-style) comes at Task 51 once the Node Graph Framework (Task 40) exists.

**Key concepts:**
- Compute shader dispatch: one thread per particle
- Dead/alive particle pool (recycle expired particles)
- Emission shapes: random point within sphere, cone direction, box volume
- Soft particles: compare particle depth with scene depth, fade when close

**Technologies:**
- Vulkano compute pipeline
- GLSL compute shaders
- Render graph integration (compute pass before render pass)

---

### Task 39: Shader Hot-Reload & Material Instancing
**Status:** ⚠️ Mostly complete — shader hot-reload works; material-instance types/serialization exist but `material_manager.rs` is not wired into the runtime render path (finish in Refactor Checkpoint #5)
**Duration:** ~1-1.5 weeks
**Prerequisites:** Task 38

**What you'll build:**
- File watcher on `.glsl` shader files — detect changes, recompile affected pipelines without restarting
- Graceful pipeline recreation (keep old pipeline active until new one compiles successfully, log errors on failure)
- Material instances: create variations of a base material by overriding specific PBR parameters (albedo color, roughness, metallic) without duplicating the entire material
- Material preview sphere in the inspector panel
- Material library: save/load material definitions as assets
- Material asset type integrated with asset browser

**What you'll learn:**
- Pipeline recreation in Vulkan (create new pipeline, swap, destroy old)
- File watching patterns for development tools
- Material instancing patterns (base material + override map)
- How to handle shader compilation errors gracefully (don't crash the editor)
- Asset hot-reload patterns

**Why now:**
- Shader iteration is currently: edit GLSL → recompile engine → restart → reload scene — painfully slow
- Material instancing reduces memory (100 red cubes share one material instance, not 100 material copies)
- Foundation for Visual Material Editor (Task 50) — needs material instance infrastructure
- Improves both engine development and content authoring workflow

**Key concepts:**
- `notify` watcher on shader directories (already used for asset hot-reload)
- Pipeline cache and recreation strategy
- Material instance = base material handle + HashMap<parameter_name, override_value>
- Shader compilation error recovery (keep old pipeline, show error in console)

---

### Task 39.4: Editor UI Theme & Widget Library
**Status:** ⛔ Superseded by the crusty-gui migration (2026-07). egui is fully removed; crusty-gui delivered the command palette, status bar, toasts, modals, dirty-state tabs, color picker, and layout persistence. The remaining goals (theme tokens, style guide, keyboard focus) move to **Task M1: Editor UX & Design System v1**; a11y/empty-states/full-undo move to UX v2 (deferred). Original egui-based plan kept below for reference.
**Duration:** ~7-9 weeks
**Prerequisites:** Task 39

Lift the editor from "egui tools" toward "real engine editor." Coherent visual language, polished interaction states, reusable UI primitives, modern-editor UX features (command palette, status bar, toasts, modals, dirty-state tracking), and live asset previews. Stays on egui — egui delivers this look once properly themed with a real custom widget library and supporting systems; no engine swap.

The task organizes into five conceptual blocks:
1. **Foundation** (Steps 1-2) — theme, typography, iconography, widget library, design-system patterns
2. **Panel rebuilds** (Steps 3-5) — hierarchy, inspector, asset browser brought up to the new standard
3. **Editor-wide UX** (Steps 6-11) — status bar, command palette, toasts, modal/dialog API, dirty-state model, layout save/restore
4. **Visual polish** (Steps 12-13) — drop shadows, color picker
5. **Preview Surfaces** (Step 14) — live render-to-texture for material/texture/material-instance previews

Steps 1-11 are pure egui painting + plumbing (no shader work). Steps 12-14 add a small amount of shader / render-to-texture work for high-ROI polish.

**Why now:**
- Task 39's inspector UI for material instances is brand new — it should ship with the new theme, not get retro-themed later
- Task 39.5 (asset editor windows) builds many new windows and benefits enormously from a widget library being already in place
- Hierarchy and inspector are the most-touched surfaces in the editor; their visual quality drives the whole "feel" of working in the engine

**What you'll build:**

**Step 1 — Theme system, typography, iconography (~3-4 days)**
- `EditorTheme` struct with palette tokens: primary, accent, 5 surface elevation levels, text-primary/secondary/disabled, semantic colors (error / warning / success / info)
- Apply theme to `egui::Visuals` and `egui::Style` — full pass over widget colors, rounding, shadows, focus rings, hover/active/inactive states
- Single dark theme for v1 (light deferred — every modern engine ships dark-first)
- Bundle `Inter` (UI font) and `JetBrains Mono` (code/path display); type scale: heading-large / heading / body / caption / mono with consistent line-heights
- Pre-rasterized PNG icon atlas (~40 icons sourced from Lucide); `IconRegistry` resource with `ui.icon(IconKind::Folder)` API
- **Accessibility / readability targets:** every text-on-background pair in the palette meets WCAG AA contrast (≥ 4.5:1 for body text, ≥ 3:1 for large text and UI components); minimum interactive row height 22px (compact) / 28px (comfortable); minimum body font size 12px; verified with a contrast-test harness that runs in the dev-only UI showcase
- **Panel density setting:** `EditorTheme.density: Density { Compact, Comfortable }` scales spacing tokens (~75% / 100%) and font tokens (~93% / 100%). Stored in user preferences; switchable at runtime via a command (registered in Step 7). Widgets in Step 2 read these tokens — they don't hardcode any spacing values.

**Step 2 — Custom widget library + design-system patterns (~5-6 days)**
New `engine/src/engine/editor/widgets/` module. All widgets are pure egui painting — no shaders, no new passes.

*Core widgets:*
- `themed_button` (primary / secondary / danger variants, optional icon)
- `toggle_switch` (replaces plain checkbox; animated thumb via `animate_bool`)
- `slider_with_input` (combined slider + numeric input, UE-style)
- `field_row` (label + value with consistent label width + alignment)
- `panel_header` (collapsible section: chevron animation, icon, color stripe)
- `asset_slot` (asset picker showing thumbnail; replaces text-path field)
- `tab_bar` (pillbox tabs for secondary windows)
- `tree_row` (hierarchy/asset row with hover, indent guide, drag handle, prefab override dot)
- `search_field` (with clear-button + fuzzy-match underline)

*Cross-cutting patterns (defined here, applied throughout the task):*
- **`SearchPopup` primitive** — one search-popup implementation that powers asset picker, component picker, command palette (Step 7), and future node picker (Task 40). Three popups must not become three implementations.
- **`EmptyState` widget + tokens** — unified pattern for "no asset selected" / "preview loading" / "failed to load" / "no results" / "missing texture." Used by inspector, asset browser, preview surfaces, search results. Avoids each panel reinventing its empty/error look.
- **State color tokens** — disabled / mixed / overridden / error / warning / success — applied uniformly across all widgets so a "disabled component" reads the same as a "disabled property" reads the same as a "disabled menu item."
- **Keyboard navigation rules** — codified once in widget code, consistent across every panel:
  - `Tab` / `Shift+Tab` cycles focus through interactive widgets in visual order (use `ui.memory_mut().request_focus(id)` and explicit focus chains where needed)
  - `Escape` closes any active popup, dropdown, modal, or rename in flight; cascades inward (innermost popup first)
  - `Enter` confirms the active control (button click, dialog accept, search-popup pick); `Ctrl+Enter` triggers the secondary action where applicable
  - `Arrow keys` navigate vertical lists (search results, hierarchy rows, asset browser tiles); `Home` / `End` jump to extremes; `Page Up` / `Page Down` step by visible-row count
  - `F2` enters rename on the focused hierarchy / asset row
  - Every widget that receives focus shows the focus ring (theme-defined, not egui's default)

*Dev-only UI showcase window:*
- Hidden behind a debug flag (`--features editor-debug` or runtime toggle); not in the user-facing menu
- One scrollable page demoing every widget × every state (normal / hover / active / focused / disabled / selected / error / warning / mixed)
- Built incrementally as widgets are written — every new widget adds a row
- Serves as design-system reference for the team and a regression check during the apply-pass steps (3-5)

**Step 3 — Hierarchy panel rebuild (~3-4 days)**
- Indent guides (vertical strokes through depth)
- Per-entity icon: pick dominant component (mesh / light / camera / UI / empty) and show icon left of name
- Visibility-toggle column (eye icon, always-visible)
- Drag-drop reorder + reparent with insertion-line feedback (`dnd_source` / `dnd_drop_zone` + custom paint of the insertion bar)
- Inline rename via double-click or F2 (swap `TextEdit` over the label on activation)
- Multi-select (Ctrl+click, Shift+click); selected rows render with accent fill
- Search bar at top (fuzzy match against names; collapse non-matching subtrees)
- Filter chips (Meshes / Lights / Cameras / Empty) — toggle buttons that filter the visible set
- Smooth foldout animation (chevron rotation + height interpolation)
- Right-click context menu: Create / Duplicate / Delete / Copy / Paste
- Prefab-override indicator (dot left of name when entity is a prefab variant with overrides — display only; editing UI is Task 52)
- Hover row highlight + clear selection contrast

**Step 4 — Inspector panel rebuild (~3-4 days)**
- Component foldout sections using `panel_header` widget — icon + 2px color stripe per category (rendering blue, physics green, animation orange, audio purple, gameplay grey)
- Drag-handle on the header gripper (`dnd_source`) to reorder components — **inspector display order only.** The reorder is persisted as inspector display state per entity (or per archetype, TBD during implementation); it does not affect runtime component storage, system iteration order, or any ECS semantics. Component order in hecs has no runtime meaning by design
- Per-property reset-to-default button (small revert arrow at row right edge, only visible when value differs from default)
- Property tooltips via `on_hover_text` on every label (descriptions filled in pass)
- "Add Component" search dropdown (custom popup with fuzzy match) replacing the current button-list
- Per-component context menu on right-click: Copy Values / Paste Values / Reset / Remove
- Multi-edit display: when multiple entities are selected and they share a component, show fields with mixed values greyed; click reveals "(mixed)" indicator (coordinated *commit* across the selection is deferred)
- Locked / disabled component visualization (greyed out section with lock icon)

**Step 5 — Asset browser polish (~1-2 days)**
- Hover-highlight tile + selection accent
- Tile / list view toggle
- Real icons per asset type (already in scope from Step 1's icon pass)
- Drag-drop into hierarchy / inspector slots
- Search with fuzzy match (uses `SearchPopup` primitive from Step 2)
- Filter chips by asset type
- `EmptyState` widget shown for "no folder selected" / "empty folder" / "no results"

**Step 6 — Status bar (~1-2 days)**
Persistent bottom strip across the main window. Composes existing data sources, no new state added — just surfaces what's already tracked.
- Left section: play/edit mode indicator, current scene name, save state ("●" dirty / "✓" saved — driven by Step 10's dirty-state model)
- Center section: notification ticker (latest non-error toast — slides in/out)
- Right section: FPS, frame time, selected entity count, GPU memory budget, shader-compile state, asset hot-reload state
- Click any segment to open the relevant panel (FPS → profiler, save state → save dialog, etc.)
- **Data-unavailable fallback rules** — every segment must render gracefully when its source isn't implemented or returns no data:
  - Numeric values (FPS, frame time, entity count): show "—" instead of zero or stale value
  - State indicators (compile, hot-reload): hide entirely when no event has occurred this session, rather than showing a "ready" steady state
  - GPU memory budget: hidden until `ResourceCounters` exposes it (currently partial); wire-up is a TODO comment, not a fake number
  - Scene name: shows "Untitled" when no scene is loaded
  - The three sections (left / center / right) are reserved slots that stay anchored to their edges. Individual segments inside a section collapse out when their data isn't available, but the section boundaries themselves don't move — so a missing FPS counter doesn't reflow the entire bar

**Step 7 — Command palette (~2-3 days)**
JetBrains-style "Find Action" — Cmd/Ctrl+Shift+P opens a search popup over registered editor commands.
- Reuses the `SearchPopup` primitive from Step 2 (consistency with asset/component pickers)
- `CommandRegistry` resource — commands register with a stable ID, display name, optional icon, optional keyboard shortcut, and category
- Fuzzy match on display name + category; recent commands surfaced first
- **In v1: commands only.** Asset/panel/setting search via the same popup deferred — different backends, want to ship the UX first
- Default keybinding registered through the existing input-action system

**v1 command list (bounded to prevent scope creep — anything outside this list is registered in a later task that owns the underlying feature):**
- *File:* New Scene, Open Scene, Save Scene, Save Scene As, Quit
- *Edit:* Undo, Redo, Cut, Copy, Paste, Duplicate, Delete
- *View:* Toggle Hierarchy / Inspector / Asset Browser / Console / Profiler, Reset Layout to Default, Switch Density (Compact/Comfortable), Toggle Dev Showcase
- *Selection:* Select All, Deselect All, Focus Selection (frame in viewport), Find Entity by Name
- *Play:* Toggle Play Mode, Step Frame, Restart from Edit State
- *Render:* Switch Debug View (Position / Normal / Albedo / Material / Depth / None), Toggle Wireframe, Toggle Grid, Toggle Gizmos
- *Asset:* Reimport Selected, Show in Explorer, Reveal in Asset Browser
- *Engine:* Reload All Shaders (Task 39 dev menu), Open Settings

Commands added by later tasks (graph editor commands from Task 40, animation commands from Task 41, etc.) register through the same `CommandRegistry` API but are not in 39.4's scope. Total v1 surface ≈ 30 commands.

**Step 8 — Notification / toast system (~1-2 days)**
Replaces console-only logging for transient user-visible events.
- `Toasts` resource — push API (`toasts.info("Saved: scene/main.scene")`, `toasts.error(...)`)
- Stacked rendering at bottom-right of the main window, max 4 visible at once
- Auto-dismiss after 4s for info, 6s for warning, 10s for error (clickable → expand to full text)
- Levels: info / warning / error / success — each maps to a state color token from Step 2
- Sources wired up: scene save, asset hot-reload (Task 39), shader hot-reload (Task 39), build complete, asset import done, validation errors
- Mirror to console (existing log) so the persistent record stays — toasts are *additive*, not a replacement

**Step 9 — Modal / dialog API (~2 days)**
Standardized blocking dialogs for actions that genuinely require user attention — paired with toasts (Step 8) which are non-blocking. Most editor flows should use toasts; modals are for decisions that affect data integrity.
- `ConfirmDialog` API: `dialogs.confirm(title, body, buttons).on_response(handler)`. Buttons are typed (`OkCancel`, `YesNoCancel`, `SaveDiscardCancel`, `Custom`); handler receives the chosen variant
- Modal stack — at most one modal visible at a time; subsequent dialogs queue and replay in order
- Backdrop dim + escape-to-cancel + enter-to-default-action (defined per dialog type)
- Built on the same `EmptyState` / state-token primitives from Step 2 so visual style matches everything else
- **Use cases wired up:** save-before-close (consumes Step 10's dirty-state), delete-N-entities confirmation, asset import warnings ("This will overwrite N references"), validation errors that block an action, "Apply Layout Reset?" for the Reset-to-Default command
- **Not** used for routine confirmations that have toasts equivalents — "Asset reimported" is a toast, not a modal

**Step 10 — Global dirty-state model + unsaved-change indicators (~1-2 days)**
Engine-side resource that tracks "what's modified since last save"; UI consumes it for indicators and save-before-close prompts.
- `DirtyState` resource with three scopes:
  - **Scene dirty** — set when entities/components mutate, cleared on save
  - **Asset dirty** — per-asset-path dirty flag (set when an asset is edited in its editor window, cleared when written to disk)
  - **Layout dirty** — set when dock state changes, cleared on session-end auto-save
- Indicators rendered uniformly across surfaces:
  - Title bar shows "●" prefix when scene is dirty (e.g., `● MyScene — Editor`)
  - Tab labels in dock show "●" suffix per dirty asset/scene (e.g., `MyScene ●`)
  - Asset browser tiles show a small dot overlay on dirty assets
  - Status bar (Step 6) summarizes scene+asset dirty count: "2 unsaved changes"
- Wired into the modal API (Step 9): closing a window with unsaved changes triggers a `SaveDiscardCancel` dialog before close completes
- **Mark-dirty discipline:** dirty marking is centralized through the editor's command/action layer, not sprinkled across systems. Every user-authored mutation already flows through an editor command (entity edits via inspector commands, asset edits via asset-editor commands, layout changes via dock commands); those command handlers call `dirty_state.mark_*()` once at the dispatch point. Random ECS systems do not call `mark_*` — keeping the responsibility centralized prevents "I forgot to mark this dirty" bugs as new systems land
- One source of truth — UI only reads `DirtyState`, never writes it; only command handlers write. Save operations clear the relevant scope on successful write

**Step 11 — Layout save / restore (~2-3 days)**
Save/restore custom dock layouts. **No named workflow presets in this task** — premature given workflow tasks (Task 41 Animation, Task 45 Scripting, Task 50 Material Graph) aren't yet shipped; presets come organically as those workflows mature.
- Persist current layout (window positions, sizes, dock state, open tabs) to `~/.config/<engine>/layout.ron` (or platform equivalent) on shutdown
- Restore on startup; fall back to default layout if file missing or invalid
- "Reset to Default" command (registered with the command palette) reverts to the built-in default layout — gated through the modal API (Step 9) since unsaved layout changes would be discarded
- **Layout file versioning + migration:**
  - `layout.ron` carries a `version: u32` field; loader matches it against the current expected version
  - When tab kinds, window kinds, or dock-tree structure changes (Tasks 41/45/50 will add new `SecondaryWindowKind` variants and likely rename or split existing ones), bump the version and register a migration function `fn migrate_v{N}_to_v{N+1}(old: &Value) -> Value`
  - Unknown tab/window kinds in a loaded layout are dropped with a warning logged (not a hard error — the user just sees an empty slot, and the layout still loads)
  - "Reset to Default" command is the always-available escape hatch when migrations fail catastrophically
- Layout file is the same format already serialized by `dock_layout.rs` — this step formalizes the load/save lifecycle, adds versioning, and registers the reset command

**Step 12 — Real drop shadows (~3-4 days)**
Step 1 sets up baseline shadow tokens (`egui::Style.window_shadow`, default popup shadow) — those are functional placeholders using egui's stacked-offset-rect rendering. This step **upgrades the shadows on elevated / floating surfaces specifically** to a soft, properly-falling-off look. Docked panels keep the baseline (subtle / none); only floating surfaces (popups, dropdowns, dialogs, drag previews) get the upgrade.
- **Primary path (no shader):** pre-baked 9-slice shadow texture (single PNG asset, blurred in an image editor); sample via egui's existing painter using UV math + `epaint::Mesh`. Zero new render passes. Handles 95% of cases.
- **Optional shader path:** a small Gaussian-blur fragment shader for *animated* shadows — e.g., panels lifting when dragged, dropdown shadow expanding on open. Only worth it if you want shadow size to animate on hover/active states. Skip if not.
- Apply to: floating panels, popups, modal dialogs, dropdown menus, drag-preview rendering. Not applied to docked panels (they don't need elevation).
- Theme tokens for shadow elevation levels (e.g., `shadow_low` for cards, `shadow_high` for modals).

**Step 13 — Custom color picker with shader-painted color spaces (~2-3 days)**
egui's default `color_edit_button_rgba` is functional but visually weak. This step adds a proper color picker as a custom widget for material/light authoring.
- Small fragment shader that takes UV + a mode flag (`hue_strip` / `hue_wheel` / `saturation_value_square` / `alpha_strip`) and outputs the appropriate color-space pixel
- Render the gradient surfaces to small offscreen textures on first display (or on-demand if hue rotates in HSV mode); embed via `egui::Image`
- Custom widget chrome around the gradients: numeric R/G/B/H/S/V/Hex inputs that round-trip with the gradient picker
- Saved swatches row (recently-used colors persist per-session; cleared on editor restart unless user pins)
- Used everywhere the editor edits color today: lights, materials, fog, post-processing settings, debug-draw colors

**Step 14 — Preview Surfaces (live render-to-texture for asset editors) (~4-5 days)**
The editor already renders mesh thumbnails / mesh-editor previews via `MeshPreviewRenderer` (offscreen render-to-texture, embedded in egui). This step generalizes that infrastructure for the *other* asset types so editor windows show real previews instead of placeholders. Architecturally distinct from Steps 1-11 (which are theme + widgets + UX); this is render infrastructure with editor consumers — bundled into 39.4 because previews are inseparable from "modern editor feel."
- Generalize `MeshPreviewRenderer` into an `AssetPreviewRenderer` with pluggable scenes:
  - **Material preview** — unit sphere with the selected material applied + 3-light studio rig + simple cube-map environment for IBL-flavor lighting (real IBL is Task 49 territory; here we use a baked low-res cubemap)
  - **Material instance preview** — same as material preview but using the `MaterialInstance`
  - **Mesh preview** — already exists; conform to the trait
  - **Texture preview** — draw the texture on a unit quad with checkered backdrop for transparency (helpful for albedo/normal/MR/AO inspection); no 3D scene needed, just a fullscreen quad pass
- Re-render on dirty: each preview tracks an invalidation flag; updated when asset changes (hot-reload), parameters change (slider drag), or selection changes
- Output as `Arc<ImageView>` registered as an egui texture, embedded in the relevant inspector panels and Task 39.5 editor windows
- Each preview runs at small fixed resolution (256x256 or 512x512), budgeted explicitly and re-rendered only when its dirty flag is set (asset reload, parameter change, selection change). Idle preview surfaces cost nothing — the previously-rendered texture is sampled directly. Per-preview cost stays bounded by resolution × number of *dirty* surfaces per frame; in practice that's a handful at most
- **Not in scope:** animation playback in clip preview (still images only at this step), audio waveform rendering (separate render path, will land in Task 39.5's Audio editor)

**Out of scope:**
- Light theme (deferred; dark-first like every modern engine)
- Per-user theme customization
- Custom OS window chrome / title-bar replacement
- Frosted-glass / backdrop blur (would need a separate render pass capturing the framebuffer behind the panel — net-negative for text contrast, deliberately skipped)
- Custom property drawers per component type (writing a custom inspector for `Transform`, etc., is a bigger system — separate task)
- Coordinated multi-edit commit across selections
- Hierarchy presentation modes beyond tree (Unreal-style "World Outliner" view)
- Animated ripple / shimmer / glow widget effects (wrong paradigm for desktop tooling)
- True linear/radial/conic gradient fills on widgets (modern flat design avoids gradients deliberately)

Each step leaves the editor in a usable shipped state — landing only Steps 1+2 already lifts the visual quality noticeably; Steps 3-5 deliver the most user-visible panel upgrades; Steps 6-11 add the editor-wide UX features (status bar, command palette, toasts, modals, dirty-state, layout persistence) that turn it from "tool" into "editor"; Steps 12-14 are the screenshot-quality polish (shadows, color picker, live previews) that make the engine read as "modern."

**Acceptance deliverables (committed to repo at task close):**
- **`docs/editor-ui-style.md` — UI style guide.** Single source of truth for everything Tasks 40/41/45/50 graph editors will need to align with: color tokens (palette, surface elevation, state colors), spacing tokens (compact vs comfortable scale), type scale, icon usage rules, widget catalogue with do/don't examples, modal vs toast decision rules, keyboard navigation contract, density behavior, dirty-state indicator conventions, layout versioning notes. Living doc — updated as new patterns land in later tasks. Cross-referenced from ARCHITECTURE.md.
- Before/after screenshots for each rebuilt panel: hierarchy, inspector, asset browser, command palette, material preview window, color picker, status bar. Used as design-system reference and regression baseline.
- Dev-only UI showcase window (built up across Step 2 onward) covering every widget × every state, runnable via debug flag — serves as the live design-system reference paired with the written style guide.
- Updated screenshots in ARCHITECTURE.md / KNOWLEDGE.md where editor diagrams currently exist.

---

### Task 39.5: Asset / Systems Editor Windows
**Status:** ⚠️ Partially complete — secondary-window infrastructure, dock/undock, and `MeshEditor` shipped (now on crusty-gui). Remaining asset-editor window types land opportunistically; not a blocker for the Multiplayer Foundation phase.
**Duration:** ~1-1.5 weeks
**Prerequisites:** Task 39, Task 39.4

Unreal-style: double-clicking an asset opens it as an OS-native window with its own winit `Window`, Vulkan `Surface`, swapchain, and egui `Gui`. Windows can be redocked into the main editor as tabs; tabs can be undocked back into their own OS windows. **Asset editor windows use the theme + widget library from Task 39.4 from day one.**

**The infrastructure already exists:** [`SecondaryWindow`](engine/src/engine/editor/secondary_window.rs), `SecondaryWindowKind`, `PendingWindowRequest`, dock/undock plumbing in `dock_layout.rs`. The `MeshEditor` already ships as a secondary window. This task **extends** that system — it does not build it from scratch.

**What you'll build:**
- New `SecondaryWindowKind` variants for the asset-editor types listed below
- Asset-browser double-click routing → emit `PendingWindowRequest` with the right kind for the file's extension
- v1 ships **basic / stub layouts** per type — full editing systems (animation graph, material graph, etc.) land in their own future tasks
- `EditorTab` ↔ `SecondaryWindowKind` round-tripping for every new variant so dock/undock works the same as for `MeshEditor`
- Open-windows session persistence (window position/size, current tabs, per-window dock state) — reopen on next launch
- Task 39.5 ships against the **current** asset extension scheme (`.material.ron`, `.matinst.ron`, `.mappingcontext.ron`). The single-segment migration to `<name>.<type>` happens in Refactor Checkpoint #5 *after* 39.5 lands; the migration pass at that time updates 39.5's references along with everything else. Avoids the ordering conflict where 39.5 would otherwise depend on a migration that hasn't run yet.

**New `SecondaryWindowKind` variants:**
- **Material** (`.material.ron`) — factors panel + texture slot pickers + **live preview sphere** (consumes `AssetPreviewRenderer` from Task 39.4 Step 14)
- **MaterialInstance** (`.matinst.ron`) — base picker + per-override checkbox/editor grid (elevates Task 39's inspector UI) + **live preview sphere** showing the resolved material with overrides applied
- **Texture** (`.png` / `.jpg` / `.ktx2` / etc.) — preview + import settings stub (sRGB, mipmaps, compression — fields wired but apply-on-save deferred)
- **AnimationClip** — timeline scrubber + bone-curve list (stub; full editing in Task 41)
- **AnimationGraph** (future, format TBD by Task 41) — placeholder window with "Editor lands in Task 41" notice + read-only graph dump
- **MaterialGraph** (future, format TBD by Task 50) — placeholder window with "Editor lands in Task 50" notice
- **Audio** (`.wav` / `.ogg` / `.mp3` / `.flac`) — waveform thumbnail + play/stop buttons + import settings (loop, gain, 3D)
- **MappingContext** (`.mappingcontext.ron`) — context layer + action list editor (elevates from inspector if not already done in `InputContext`)
- **Prefab** (future, format TBD) — mini-viewport with read-only entity tree (full prefab editing deferred)

**Existing variants reused as-is:** `Mesh`, `Hierarchy`, `Inspector`, `AssetBrowser`, `Console`, `Profiler`, `InputSettings`, `InputAction`, `InputContext`.

**Why now:**
- Pre-Task-40 surface area for graph editor stubs (Animation Graph / Material Graph placeholders) means later graph tasks plug into existing routing rather than inventing UI integration
- `MeshEditor` is the only secondary-window editor today; extending the registry surfaces any architectural rough edges before `Task 40-50` add ten more

**Out of scope:**
- Scene editing (already in the main viewport)
- Cross-window tab drag-drop — works today via dock-then-undock; native drag-between-windows is polish, deferred
- Apply-on-save for texture import settings — fields wired, persistence deferred
- Real animation timeline / curve editing — stub only; Task 41 fills in

---

## 🔄 Refactor Checkpoint #5: Production Readiness Review
**Status:** ⚠️ Core items done (material-instance wiring, asset-extension migration — commit 1b919e9); perf/threading/code-quality review passes remain optional before M0
**Duration:** ~1 week
**Prerequisites:** none (Tasks 26–39 complete; crusty-gui migration complete)

**Revised 2026-07:** this checkpoint now gates the **Multiplayer Foundation phase (M0–M8)**, not Task 40 — node graphs are deferred until after the multiplayer arc. egui-era items were dropped (migration already done). Scope is deliberately slim: roadmap status sync (done), the asset-extension migration below, and material-instance runtime wiring.

### Material Instance Runtime Wiring (finish Task 39) — ✅ Done (commit 1b919e9)
- `MaterialManager` wired into `resolve_material_sets`: bases registered from `.material` defs, `.matinst` instances resolve to descriptor sets; hot-reload evicts stale instances
- Exit met: `content/models/Duck_red.matinst` renders the Duck with a red tint (verified in editor 2026-07-15)

### Performance:
- Profile against Task 26 baselines — measure cumulative gains from all optimizations
- Memory leak audit (asset loading/unloading cycles, play mode enter/exit cycles)
- Identify any performance regressions introduced by new systems (animation, audio, particles)

### Threading Readiness:
- Verify ALL systems declare access patterns (Task 32 contract)
- Eliminate any remaining undeclared shared mutable state
- Verify asset loading is structured as async-friendly work
- Confirm scripting/node APIs route through commands, not raw world access

### Code Quality:
- API cleanup for public interfaces that accumulated debt
- Full test suite pass (Task 28 tests + any added since)
- `cargo clippy --all-targets --all-features` clean
- `cargo fmt --check` clean
- Documentation update (ARCHITECTURE.md, KNOWLEDGE.md)

### Asset Extension Scheme Normalization — ✅ Done (commit 1b919e9)
Implemented: classifier/savers/scanners/watcher accept both schemes (legacy warns); `tools/migrate_asset_extensions` (dry-run default, `--apply`, reference rewriting) migrated `content/` + `assets/`.

**Decision:** drop the `.ron` suffix on engine-owned RON assets. Files move from `<name>.<type>.ron` to `<name>.<type>`. The **final dot-segment** is the asset type discriminator (so `foo.test.material` still classifies as a material — the leading dots are part of the basename, not type tags). The serialization format (RON) stops being part of the filename.

**Migration map:**
| Before | After |
|--------|-------|
| `foo.scene.ron` | `foo.scene` |
| `foo.material.ron` | `foo.material` |
| `foo.matinst.ron` | `foo.matinst` |
| `foo.inputaction.ron` | `foo.inputaction` |
| `foo.mappingcontext.ron` | `foo.mappingcontext` |

`foo.mesh.ron` import sidecars are **not** renamed — stripping `.ron` would collide with the binary `foo.mesh` file. They stay hidden metadata (classified `Unknown` in the asset browser); references inside them are still rewritten by the migration tool.

Future asset types introduced after this checkpoint (Task 40's `.graph` / `.subgraph`, Task 41's `.animgraph`, Task 45's `.vscript`, Task 50's `.matgraph`, Task 47's `.prefab`, etc.) follow the same `<name>.<type>` form from day one.

**What ships:**
- **Migration script in `tools/`** with `--dry-run` mode (default) and `--apply` mode
  - Walks the content dir, renames `*.<type>.ron` → `*.<type>` on disk
  - **Updates serialized references inside the assets** themselves: scenes carry `mesh_path` / `material_paths` / etc.; prefabs carry component paths; mesh sidecars carry material slot paths. The script rewrites these strings, not just the filenames on disk. Runs as part of the same pass.
  - Reports a per-file summary (files renamed, references rewritten per file, any mismatches)
- **Tests** for the migration logic: golden-file fixtures with both old and new schemes, asserting the rewrite is byte-identical to a hand-authored "after" file
- `AssetType::extensions()` map updated to the single-segment list (`["material"]`, `["matinst"]`, `["mesh"]`, etc.)
- Asset browser classifier + watcher dispatcher audited — both currently key on the multi-segment form; switch to the final-segment rule
- **Old-asset deprecation policy:** loaders **emit a warning** when they encounter `*.<type>.ron` (with a pointer to the migration script) and load successfully via the legacy path. After two minor versions, the loader fallback is removed and old files fail hard. Decision rationale: zero-disruption upgrade for users who haven't run the migration yet, with an explicit deprecation horizon.
- Texture/audio extensions (`.png`, `.wav`, etc.) untouched — they're third-party formats, not ours
- Editor file associations documented for VSCode/RustRover so the new extensions get RON syntax highlighting (`*.material → ron`, etc.)
- Cross-doc update pass: this roadmap, `VULKANO-39-*`, `TASK-39-*`, ARCHITECTURE.md, KNOWLEDGE.md

### Task 40 Readiness Subsection
**Deferred with Task 40** — execute this subsection when node graphs are scheduled, after the Multiplayer Foundation phase.

The graph framework lands in Task 40. This subsection verifies the foundations it needs are in place:
- **Graph asset save/load path decided** — RON via the new `<name>.<type>` scheme; serializer registered alongside scene/material; load path goes through `AssetManager`
- **Asset references support graph/subgraph dependencies** — `Vec<String>` path lists generalize cleanly to "graph references graph" without schema changes; verified via a dummy graph asset that references another dummy graph
- **Secondary window host can open graph-like editors as stubs** — the `AnimationGraph` / `MaterialGraph` placeholder windows from Task 39.5 confirm the routing works; Task 40 swaps the placeholder body for the real editor
- **Command-only mutation path verified** — every system that will be exposed to scripting/node execution mutates world state via `Commands` (not raw `&mut World`); audit every system added in Tasks 31–39 against Task 32's access-declaration contract
- **Serialization/versioning test harness ready** — graph schema migrations require a per-node-type version number + migration function; harness validates that an "old" graph asset round-trips through the migration path. No real migrations exist yet (no graph types yet) — this delivers an empty-but-functional harness for Task 40 to plug into

### Exit Criteria
The checkpoint is complete when **all** of the following are green:
- ✅ `cargo test --workspace --all-features` passes
- ✅ `cargo clippy --workspace --all-targets --all-features -- -D warnings` clean
- ✅ `cargo fmt --check` clean
- ✅ Editor build (`--features editor`) and standalone/runtime build (`--no-default-features` if applicable, otherwise default) both pass and run without panics on startup
- ✅ Benchmark report produced against Task 26 baselines, no unexplained regressions
- ✅ Access-declaration audit: zero systems without declared access patterns
- ✅ Asset migration script tested on the engine's sample content directory; dry-run on real user content directory completes without errors
- ✅ Loaders emit deprecation warnings for `*.<type>.ron` files; legacy load path still functional
- ✅ ARCHITECTURE.md and KNOWLEDGE.md reflect the new asset naming scheme and the secondary-window editor architecture
- ✅ Material instances render at runtime (Task 39 closed out)
- ~~Task 40 readiness items~~ — deferred with Task 40

---

## Phase M: Multiplayer Foundation (Tasks M0–M8)

**Added 2026-07.** Goal: a **working multiplayer engine** for an open-world MMO (WoW-like pacing) that also serves co-op sessions. The proof point is a **networked co-op slice**, replacing the old single-player vertical slice milestone.

**Numbering:** M-prefix task IDs avoid renumbering Tasks 40–60 and breaking existing cross-references. This phase runs **before** Phase 11 — node graphs and most of Phases 11–15 are deferred until after it (see per-task annotations below).

**Design anchors** (full rationale in `docs/DECISIONS.md`):
- **ADR-014** — SpacetimeDB as backend; backend-neutral command interface in `game_shared`; renet/QUIC fallback
- **ADR-015** — server-authoritative *kinematic* movement; cosmetic-only client Rapier; no determinism requirement (prediction + reconciliation)
- **ADR-016** — spike-first go/no-go gating (M0) before any engine networking

**Top risks** (from design review with gpt-5.6-Sol):
1. False-positive spike — bots must model hotspots, churn, and combat fan-out, not uniform wandering
2. Client/server movement parity across collision-chunk seams (M2/M6 parity tests)
3. Identity/lifecycle coupling — ghost state from entity respawn/zone transfer (M5 World Identity Contract)

**crusty-gui:** upgrade tasks are inserted into this phase when a milestone needs them (per its own ROADMAP.md post-parity phases), rather than pre-scheduled.

---

### Task M0: SpacetimeDB Scale Spike (Net-0)
**Status:** ✅ Complete — **GO** (per-module ceiling ~500 uniform / ~150–200 per crowd / ~110–135 Mbps delivery; sharding + interest-management requirements recorded in the spike doc)
**Duration:** ~2 weeks
**Prerequisites:** Refactor Checkpoint #5

**Go/no-go gate for M5–M8.** Throwaway spike, **no engine integration**: standalone SpacetimeDB module (move/cast/chat reducers, cell-filtered subscriptions) + headless console bot clients, run at a **300 / 3,000 / 30,000 bot ladder** with hotspot, churn, and raid-moment scenarios. Pass criteria fixed up front; deliverable is the per-module ceiling and the implied sharding/zoning strategy for M8. No-go triggers the renet/QUIC fallback behind the same `game_shared` command interface.

**Full plan:** [VULKANO-M0-SPACETIMEDB-SPIKE.md](https://github.com/nstoilov99/crusty-engine/blob/6b9e008/docs/roadmap/VULKANO-M0-SPACETIMEDB-SPIKE.md)

---

### Task M1: Editor UX & Design System v1
**Status:** 🔀 Superseded by **Task M10** (mockup-driven scope: full design-system
restyle + settings windows — see `VULKANO-M10-EDITOR-UX.md`)
**Duration:** ~2 weeks (hard time-box)
**Prerequisites:** none (can overlap M0)

Inherits the surviving goals of superseded Task 39.4, now on crusty-gui:
- **Theme tokens**: single source of palette/spacing/typography tokens in crusty-gui's style system; kill ad-hoc colors in panels
- **Style guide**: short written guide (docs/) — when to use which widget, spacing rules, semantic colors
- **Keyboard focus**: consistent focus order and visible focus rings across editor panels

**Out of scope (→ UX v2, deferred):** accessibility audit, empty-state designs, full undo coverage of every editor action. The time-box is deliberate: editor polish must not delay the multiplayer arc.

---

### Task M2: Collision Pipeline v1
**Status:** ✅ Complete (2026-07-17 — see `VULKANO-M2-COLLISION-PIPELINE.md`)
**Duration:** ~2 weeks
**Prerequisites:** M0 go decision

The foundation of server-authoritative movement (ADR-015):
- **Cooked static-collision chunks**: offline cooking of scene static geometry into a compact, versioned binary format (heightfield/trimesh + AABB tree), partitioned into chunks aligned with the world grid (M3)
- **Version stamp** in every chunk; client and server refuse to mix versions
- Consumed **identically** by client Rapier queries and server WASM shape-casts — one loader crate in `game_shared`
- Parity test: identical shape-cast batteries run against the same chunk on both loaders; results must match within tolerance

---

### Task M3: Greybox World v1
**Status:** ✅ Complete (2026-07-17) — see `VULKANO-M3-GREYBOX-WORLD.md`
**Duration:** ~1-2 weeks
**Prerequisites:** M2

A partitioned test world, ugly on purpose (real terrain is deferred Task 46):
- Grid-partitioned **terrain proxy** (heightfield greybox) + M2 collision chunks per cell
- Traversal content: slopes, steps, gaps, a vertical structure — exercises the kinematic controller's full move set
- Big enough to span multiple zones/cells so M4/M5/M8 have something real to stream and subscribe to

---

### Task M4: Zone & Chunk Lifecycle
**Status:** ✅ Complete (2026-07-17) — see `VULKANO-M4-ZONE-CHUNK-LIFECYCLE.md`
**Duration:** ~1-2 weeks
**Prerequisites:** M3

Scene management **scoped to what multiplayer needs** (absorbs old Task 43; general scene transitions/loading screens stay deferred):
- Load/unload world cells (render assets + collision chunks) around the local player
- Entity spawn/despawn tied to cell lifecycle, with stable identity across unload/reload (EntityGuid, ADR-013)
- Async loading budget — no frame hitches on cell boundaries

**Full plan:** [VULKANO-M4-ZONE-CHUNK-LIFECYCLE.md](https://github.com/nstoilov99/crusty-engine/blob/6b9e008/docs/roadmap/VULKANO-M4-ZONE-CHUNK-LIFECYCLE.md)

---

### Task M5: Net-A — Connection, Identity & Replication
**Status:** ✅ Complete (2026-07-19 — see `VULKANO-M5-NET-A-CONNECTION-IDENTITY.md`)
**Duration:** ~3 weeks
**Prerequisites:** M0 go, M4

First engine↔SpacetimeDB integration, through the `game_shared` command interface only:
- Auth/session + entity **ownership** model
- **Schema versioning** from day one (client/server schema mismatch = clean refusal, not corruption)
- Input **sequence numbers** and server ack; **clock sync** estimate
- **Reconnect** flow: resubscribe, state snapshot, no duplicate entities
- **World Identity Contract** (named subtask): one written contract covering EntityGuid ↔ server row id mapping, **spawn generations + tombstones** (kills ghost-state class of bugs), and identity across zone transfer — reviewed before code
- Transform sync + interpolation for remote entities; basic zone-scoped visibility (crude, replaced by M8)
- **Server persistence schema** (absorbs old Task 42 for networked state — SpacetimeDB tables *are* the save system)

---

### Task M6: Net-B — Server-Authoritative Movement
**Status:** ✅ Complete (2026-07-19 — see `VULKANO-M6-NET-B-MOVEMENT.md`)
**Duration:** ~3 weeks
**Prerequisites:** M5

ADR-015 made real:
- **Shared kinematic character controller** in `game_shared`, compiled into client and server WASM; shape-casts vs M2 chunks (walk, slope, step, jump, gravity)
- **Client prediction + server reconciliation** (input seq numbers from M5); smooth correction, no rubber-banding at WoW-pace movement
- **Parity test suite**: recorded input traces replayed on both sides; divergence across chunk seams is the named failure mode to hunt
- **Grounding seam designed day one** (implementation of moving platforms deferred to M6.5): controller state carries ground entity id + generation, local anchor point, inherited platform velocity, loss-of-ground rules — so platforms/elevators later require no rewrite
- Server-side **AoE spatial broadphase** (cell-indexed queries) and **hitscan + simple projectile** paths — the combat primitives M7 needs

**M6.5 (deferred):** moving platforms/elevators using the grounding seam.

---

### Task M7: Net-C — Authoritative Combat & Thin HUD
**Status:** ✅ Complete (2026-07-20 — see `VULKANO-M7-NET-C-COMBAT.md`)
**Duration:** ~3 weeks
**Prerequisites:** M6

- Server-authoritative **ability system**: GCD + per-ability cooldowns, resource costs (mana/energy), range + line-of-sight + **target legality** checks, cast times with **interruption** rules
- Combat resolution as reducer transactions (damage, death, respawn via spawn generations)
- **Exploit tests**: replayed/forged/reordered inputs, cooldown bypass attempts, out-of-range casts — server must reject all
- **Thin HUD in crusty-gui** (absorbs the minimal slice of old Task 55; the general in-game UI framework stays deferred): action bar with cooldown sweeps, cast bar, target frame, connection-state indicator

---

### Task M8: Net-D — Interest Management & Load
**Status:** ✅ Complete (2026-07-20 — see `VULKANO-M8-NET-D-INTEREST.md`; load results in `M8-LOAD-REPORT.md`)
**Duration:** ~2-3 weeks
**Prerequisites:** M7

- **Indexed zone/cell membership** with **hysteresis** (no subscription thrash at cell borders)
- **Layered subscriptions**: near = full state, far = coarse (position/name only), out = none
- Load tests against M0's bot harness patterns, now through the real engine client; compare against the M0 ceiling and the thresholds it set
- Sharding/zoning strategy from M0's report implemented as far as the slice needs

---

### Task M9: Multiplayer Packaging — Client & Server Build Targets
**Status:** ✅ Complete (see `VULKANO-M9-MP-PACKAGING.md`)
**Duration:** ~1 week
**Prerequisites:** M5 (can run any time after; the Co-op Slice milestone consumes it)

Extends Task 25's export (✅ standalone Windows builds) with **build targets**.
Note the SpacetimeDB shape: there is no dedicated server executable to compile —
the "server build" is the WASM module plus a publish step.

- **`standalone` target**: the existing Task 25 pipeline, unchanged
- **`mp-client` target**: Task 25 bundle + a connection config (server URI, db
  name) as a RON file next to the exe — editable post-build, no recompile to
  point at a different server
- **`mp-server` target**: `spacetime build` the module + publish script; two
  destinations: local standalone instance (dev) or a rented host (prod)
- **Host-locally convenience** (Unreal listen-server analogue): one script
  spawns `spacetime start`, publishes, launches the packaged client against
  localhost — the packaged play-test loop
- **Version stamping**: client and module carry a matching build id; client
  warns on mismatch at connect (schema drift is otherwise a silent desync)

---

### Task M9.5: Packaged Co-op Verification
**Status:** ✅ Complete (two-machine hour soak skipped by decision, 2026-07 — runbook remains at `M9.5-COOP-RUNBOOK.md` if ever needed; see `VULKANO-M9.5-COOP-VERIFICATION.md`)
**Duration:** ~2-3 days
**Prerequisites:** M8, M9

Prove the *packaged artifacts* — not the dev environment — deliver the co-op
slice. No cargo, no editor, no source checkout on the test machines.

- **Smoke script (CI-able)**: publish module to a local standalone instance,
  launch the packaged client, assert connect + own-entity spawn within N s,
  exit clean
- **Two-machine internet test**: the Co-op Slice milestone acceptance run
  entirely on M9 builds (one publishes to the rented host, both clients join)
- **Load sanity**: point the M0 bot harness at the packaged-published module;
  numbers must match the M0/M8 baselines (catches shipping-profile and
  cooked-content regressions)

---

### Task M9.6: Editor Net Play Modes & Server-Announced World
**Status:** ✅ Complete (full plan + close-out: `VULKANO-M9.6-EDITOR-NET-PLAY.md`)
**Duration:** ~4-6 days
**Prerequisites:** M9 (consumes its net config, publish params, host-local logic), M9.5

UE-style **Net Mode** in the editor play settings, plus the **Server
Default Map** analogue folded in:

- **Server-announced world**: module `config` table gains `world_scene`
  (protocol v6); clients load the announced scene instead of hardcoding
  `greybox.scene` — kills the connected-but-wrong-scene bug class
- **Play Standalone**: today's play mode, unchanged
- **Play As Client**: `NetSession` created on play-enter / torn down on
  play-exit against the configured server (today it only exists via
  startup CLI args) — includes play-mode snapshot/restore handling of
  net-spawned proxies
- **Play As Listen Server**: Play-As-Client + auto-start local
  SpacetimeDB and publish if needed (there is no true listen server in
  SpacetimeDB — the sim always runs in the SpacetimeDB process; this is
  the launcher analogue)
- **Number of Players**: spawn N−1 extra standalone client processes
  with `--connect`

---

### Task M10: Editor UX & Design System v1 (Crusty Theme Tokens)
**Status:** ✅ Complete — see `VULKANO-M10-EDITOR-UX.md`
**Duration:** ~3–4 weeks
**Prerequisites:** M9.6 (absorbs superseded Task M1)

Implements the Crusty Design System mockup (`docs/mockup/`, local) at ≥95%
fidelity:

- **Semantic token system**: 9 surfaces + 3 accents + invariant
  selection/status/axis/type colors; four presets (Steel default, Tidepool,
  Graphite, Rusty), live-switchable; zero hard-coded colors in panels
- **Fonts**: bundled IBM Plex Sans + JetBrains Mono, multi-family text runs
- **Widget state ladder + keyboard focus**: five states everywhere, focus
  rings, Tab traversal; new primitives (toggle, chips, mixed checkbox,
  structured tooltip, spinbox caps)
- **Full Edit menu** (History / clipboard / Configuration) with entity
  Cut/Copy/Paste
- **Settings windows**: Editor Preferences (`editor_prefs.ron`, live-apply;
  PlaySettings migrates here) + Project Settings (`project.ron`, checked in
  — the file Task 39.8's plugin manifest later extends)
- **Panel restyle**: chrome, hierarchy, inspector axis/asset-reference
  fields, asset browser, console, profiler, status-bar command palette

---

### 🎯 Milestone: Networked Co-op Slice
**Status:** ✅ Achieved (M0–M10 complete; hour soak waived, 2026-07)
**Replaces the old "Single-Player Vertical Slice" as the engine's first proof point.**

A friend can join over the internet: both players traverse the greybox world (M3), see each other move smoothly (M6), fight mobs and each other with abilities (M7), disconnect and reconnect without ghosts (M5), while the server holds authority throughout — **running the packaged M9 builds, verified per M9.5**. Runs for an hour without desync, leak, or crash.

---

### Deferred until after the Multiplayer Foundation phase
Node graphs (40, 41, 45, 50, 51, 53, 57), visual terrain (46), sky/atmosphere (47), CSM (48), IBL/GI (49), full asset cooking & streaming (44), general in-game UI framework (55 remainder), parallel ECS (58), Editor UX v2 (a11y, empty states, full undo).

---

### 🔄 Refactor Checkpoint #6: Rendering API Cleanup (slim)
**Status:** ✅ Complete (2026-08-10, commits `1fe455b` items 1-2, `bc64b1f` item 3, `b382e44` items 4-5, `6af6ccc` adversarial-review fixes — of note: item 3's declared `ssao_blurred` read revealed that SSAO was previously culled out entirely, i.e. "SSAO enabled" rendered nothing before this checkpoint; it now actually runs when enabled). All exit criteria verified: legacy `render_*` deleted + all feature combos build; resize exercised editor + standalone (programmatic SetWindowPos passes) with zero validation errors; adding a pass touches 3 sites (pass file, constructor + `passes_mut()` registration, one `add_pass_with` block). Net ~-1000 lines. Scope note: SSAO sample count NOT surfaced — baked into `ssao.frag` (fixed 64-tap kernel loop); exposing it is a shader change, not a refactor.
**Duration:** ~3-4 days (items 1-3 are each self-contained, afternoon-to-day sized)
**Prerequisites:** none

From the 2026-08 rendering API audit (Claude + Codex pass over `engine/src/engine/rendering/`). Verdict: the internals are sound — `FramePacket` thread boundary, render-graph core (sorted/culled/tested), `ArcSwap` hot-reload registry — but the *authoring* surface accumulated debt. In priority order:

1. **Retire the legacy `common/renderer.rs` facade.** The five `render_*` methods (~400 lines: sprite/mesh paths) are dead code presenting a misleading API — per-mesh acquire/present, blocking `wait(None)`, hardcoded texture load in `new()`. Keep only the bootstrap (device/swapchain/allocators, `submit_and_present`), folded into the existing `GpuContext`/`SwapchainState` split.
2. **Per-pass resize/rebind trait.** `DeferredRenderer::resize` is a hand-maintained chain (gbuffer → SSAO → bloom → luminance → composite → plankton); one missed recreation = stale-descriptor crash on window resize, and resize errors are only logged on the render thread. A `DeferredPass` trait (`resize` + `rebind(inputs)`) turns the chain into a loop; propagate the errors.
3. **Execution closures on the render graph.** Dispatch is a stringly-typed `match pass_name` (`deferred_renderer.rs:903`) — an unmatched name silently does nothing, and declared reads/writes aren't checked against what passes actually touch. Attach execution at `add_pass` (closure or enum dispatch) so the graph owns execution, not just ordering. Prerequisite if 39.8 plugins or Phase 12/13 tasks ever inject passes.
4. **`PassPipelineBuilder` helper** for the shared `GraphicsPipelineCreateInfo` recipe — bloom alone builds three near-identical pipelines (~145 lines); SSAO/luminance/composite repeat the same fullscreen-pass boilerplate. Also makes registering all passes for hot reload (today: only Geometry/Lighting) nearly free.
5. **Small debts:** typed `RenderError` at the module boundary (replace `Box<dyn Error>`); builder constructors for `PbrMaterial`/`MaterialInstance` (8-12 positional args); camera near/far through `FramePacket` (plankton hardcodes 0.1/1000); once-per-path warning when a mesh/material path fails to resolve (`render_loop.rs` silently skips/defaults today); bloom mip count + SSAO sample count surfaced through `PostProcessingSettings`.

**Explicitly not in scope:** full retained-mode render graph (automatic barriers, transient aliasing) — with nine fixed passes the payoff isn't there. Revisit only when plugin-injected passes become real.

**Exit criteria:** legacy `render_*` methods deleted, all feature combos build; resize exercised in editor + standalone with zero stale-descriptor validation errors; adding a pass touches ≤3 sites (pass file, constructor, graph registration).

---

### Task 39.8: Plugin System & Module Registry
**Status:** ✅ **Complete** (2026-08-10) — plan + binding rulings in `docs/roadmap/VULKANO-39.8-PLUGIN-SYSTEM.md`; architecture in `docs/ARCHITECTURE.md` ▸ Plugin System; author guide in `docs/PLUGINS.md`
**Prerequisites:** Task 40 (registry contract), Refactor Checkpoint #6

**Commit map** (one commit per package, each gated independently):

| Package | Commit | What landed |
|---|---|---|
| P1 — trait + PluginSet + manifest | `cc5b010` | `EnginePlugin`, `PluginManifest`, `PluginError`, staging `PluginContext`, topo-ordered `build_all` with commit-on-Ok, `plugins` in `project.ron`, `ClientGamePlugin` ported, `GamePlugin` deleted, standalone plugin position unified |
| P2 — editor init-order refactor | `46b1d7e` | registries-then-content in `App::new()`, one world-population helper for all five content moments, `world_and_resources_mut`, fallible `on_world_loaded` |
| P3 — dev_nodes conversion | `c89ea3e` | `DevNodesPlugin` (first real plugin), registry-parity golden, doc-level unregistered-type save round-trip |
| P4 — editor extension points | `0bd9473` | `EditorTab::Plugin`, `PluginPanel`/`PluginSettingsPage` + `PluginPanelCtx`, View ▸ Panels, layout persistence + missing-panel placeholder |
| P5 — Rapier extraction | `b6fffc2` | `RapierPhysicsPlugin` (step system, body registration via `on_world_loaded`, collider overlay hook), `depends_on` cascade, play-enter gating, inspector inert note, gameplay-disabled hint |
| P6a — relaunch mechanics | `61fb30f` | `ReplaceFileW` atomic config writes, `--wait-parent` + `OpenProcess`/`WaitForSingleObject` handle wait, manifest facts |
| P6b — Plugin Manager UI | `67ed6d6` | two-pane manager as a Project Settings page, full D8 state ladder, cascade warning, Relaunch Now |
| P7 — export features + close-out | `d37bd82` | `--no-default-features --features <base + enabled runtime>`, `EditorOnly` never ships, build-dialog visibility, docs |

**Verified at close-out:** export with base features only is 17,317,376 bytes
and contains no `dev_nodes` fixture strings; forcing `dev_nodes` in adds
12,800 bytes and the fixture content appears — i.e. the `EditorOnly` rule
strips something real. HUD survives `--no-default-features`. Packaged bundle
runs from its own output directory.

**Deferred, honestly:**

1. **`physics_rapier` cannot be stripped from exports.** It has no Cargo
   feature, and adding one would not help: D7 deliberately keeps
   `PhysicsWorld`, the components, scene serialization and the inspector in
   engine core, and `rapier3d` is a non-optional dependency used by 16 files
   (collision cooking, prefabs, counters, character movement, …). A
   `plugin-rapier` feature would gate ~100 lines while the crate stayed
   linked — a near-zero saving and a false promise in the manager. Real
   stripping requires the reflection-lite component-registry arc that D2 put
   out of scope. Disabling physics remains a *runtime* configuration.
2. **Plugin Manager: no "Copy error" button** on the failure detail (the
   mockup has one; not part of D8's state contract).
3. **Filter-segment counts** render inside the segment label rather than as a
   separately-colored span — the shared `segmented_control` widget takes
   `&[&str]`.
4. **Orphan rows show no kind chip**: a plugin that is not in this build has
   no known `kind`, so the manager declines to assert one.
5. **Floating plugin panels** take their OS window title from the plugin set,
   but `float_window_attrs` still falls back to the panel id for anything it
   cannot resolve.
6. **Component types, asset types and render passes** remain non-registrable
   (D2). Steam SDK and the Gameplay Ability System remain follow-on plugin
   candidates, unblocked by this task.
7. **`streaming_acceptance::flythrough_streaming_stays_within_budget`** fails
   on this machine both before and after the whole task — a pre-existing
   machine-speed budget test, unrelated to plugins.

<details>
<summary>Original plan bullets (superseded where they differ)</summary>


Engine functionality as discoverable, toggleable units (Unreal-plugin analogue,
Rust-shaped). **Two-tier model** (revised 2026-08-10 — the original "flip =
recompile" toggle was rejected: a shipped editor must be usable by
non-programmers): tier 1 = compiled-in plugin crates whose *activation* is a
per-project manifest read at startup — **toggle = restart only, never a
rebuild**; Cargo features remain the packaging tool (game export strips disabled
plugins; editor ships batteries-included). Tier 2 (future, shape-preserved only)
= binary plugins via a C-ABI/WASM seam at narrow extension points
(GDExtension/Zellij precedent).

- `EnginePlugin` trait: one entry point (`fn build(&self, ctx)`) staging systems,
  resources, node types, editor panels/settings pages; commit-on-Ok so a failing
  plugin is skipped cleanly and surfaced in the Plugin Manager.
- **Project manifest** (`plugins` in `project.ron`): per-project enabled set,
  VCS-checked-in; unknown-in-this-build entries preserved, dependency cascade
  enforced; Plugin Manager settings page + restart flow.
- Registry unification with Task 40's node/component registry (that design
  already reserves runtime registration "for future plugins").
- **First candidates, in extraction order:**
  1. **Physics (Rapier)** — currently hard-wired; extracting it proves the
     seam on the hardest case (2D physics becomes a sibling plugin later)
  2. **Steam SDK** (steamworks wrapper: achievements, overlay, rich presence)
  3. **Gameplay Ability System** — refactor M7's server-authoritative ability
     code into a reusable plugin
- **Discipline starting now** (costs nothing): new subsystems are built as
  self-contained modules with a single registration entry point, so extraction
  into plugins is mechanical, not surgery.

</details>

---

---

### Task 40: Node Graph Framework & Custom Node SDK
**Status:** ✅ Complete — plan + close-out: `VULKANO-40-NODE-GRAPH-FRAMEWORK.md` (all packages P0–P9 shipped; minimap cut after hand-testing in favor of F/A frame shortcuts; crusty-gui gained the Phase 22 `Canvas` pan/zoom primitive)
**Duration:** ~2-2.5 weeks
**Prerequisites:** Refactor Checkpoint #5

This is the highest-risk, highest-value infrastructure task in the roadmap. The node graph framework is used by six subsequent tasks (animation, scripting, materials, VFX, audio, AI). Getting it right matters more than getting it fast.

**Phase A — MVP (~1.5 weeks):**

*Graph Data Model:*
- Graph, node, pin, edge as plain data structs (no behavior, pure data)
- **Stable IDs** for node types and pins — string slugs, not display names (`id = "set_world_position"` is stable, `name = "Set World Position"` is a display label that can change freely without breaking saved graphs)
- Pin type system: base types (float, vec2, vec3, vec4, color, bool, enum, texture, mesh, entity, execution flow), extensible per domain
- **Realm metadata** on node types: `editor`, `client`, `shared`, `server_safe` — validated at graph compile time, prevents authority violations before networking even exists
- **Pure/impure classification**: pure nodes compute values (cacheable, no side effects), impure nodes emit commands (require exec flow pins, ordered execution)
- **Deterministic flag**: same inputs always produce same outputs (matters for networking, replay)

*Node Registry:*
- `NodeRegistry` with manual `register()` API — the core registration mechanism
- Nodes registered by stable ID, looked up by ID, displayed by name/category
- Registry supports runtime registration (for future plugins/hot-reload), not just static linking

*Graph Editor UI:*
- Canvas viewport with pan (middle-mouse drag) and zoom (scroll)
- Node rendering: header with name/color, typed input/output pins, body content area
- Connection drawing with type validation (float→float OK, float→texture ERROR, exec→exec OK)
- Node search/create menu (right-click → type to search → filtered by category)
- Selection, multi-select, box select, delete, copy/paste, duplicate
- Node grouping and comment boxes (organize complex graphs visually)
- Minimap for navigation in large graphs

*Subgraphs:*
- **Subgraph / reusable graph functions** — a graph that can be used as a single node inside another graph
- Defined inputs/outputs become the subgraph node's pins
- Prevents spaghetti: users create a "DamageCalculation" subgraph and reuse it everywhere
- Subgraphs are assets (saved/loaded independently, referenced by other graphs)

*Serialization & Versioning:*
- Graph asset serialization (save/load as RON assets, keyed by stable IDs)
- **Graph versioning with schema migration**: when a node type changes (pin added, removed, renamed, type changed), saved graphs that use that node type are migrated automatically
- Version number per node type definition, migration functions registered per version

**Phase B — Macro Layer (~3-4 days):**

*Proc Macro Crate (`node_graph_macros`):*
- Shared derive logic: parse struct fields, extract pin attributes, generate `NodeDescriptor` implementation
- Type mapping: Rust types → pin types (f32 → Float, glm::Vec3 → Vec3, Entity → Entity, ExecPin → Exec)
- Metadata extraction: id, name, category, pure/impure, realm, deterministic
- `inventory`-based auto-registration as one backend feeding into `NodeRegistry`
- Manual registration remains available (for runtime plugins, dynamic loading, hot-reload)
- First domain macro: `#[derive(AnimationNode)]` (immediately used by Task 41)

*Custom Node Declaration:*
```rust
#[derive(ScriptNode)]
#[node(
    id = "damage_zone",           // Stable ID for serialization/migration
    name = "Damage Zone",         // Display label (can change freely)
    category = "Gameplay",        // Search menu organization
    pure = false,                 // Emits commands (impure)
    realm = "shared",             // Valid in client + server graphs
    deterministic = true,         // Same inputs → same outputs
)]
pub struct DamageZone {
    #[input(pin = "exec")]
    exec_in: ExecPin,
    #[input(label = "DPS")]
    dps: f32,
    #[input(label = "Radius")]
    radius: f32,
    #[output(pin = "exec")]
    exec_out: ExecPin,
    #[output(label = "Entities Hit")]
    hit_count: i32,
}
```

**Non-goals for Task 40:**
- Domain-specific node libraries (each consumer task builds its own)
- Domain-specific compilers/evaluators (each consumer implements its own backend)
- Any game-specific logic

**What you'll learn:**
- Graph data structure design and traversal algorithms
- Proc macro development in Rust (derive macros, attribute macros)
- egui custom widget development (canvas, nodes, connections)
- Asset versioning and schema migration patterns
- Type system design for visual programming

---

---

### Task 41: Animation Graph (Node-Based)
**Status:** ✅ **Complete** (PR #8, 2026-09-02; editor rounds through 2026-09). Shipped: state machines with blend trees, 1D/2D blend spaces (`.blendspace`), transitions with embedded rule graphs (peek overlay), state aliases (replacing Any State), transition badges, parameters/triggers, anim events, play-once slot, nested sub-state-machines (file-backed), parameter strip + viewport preview, per-document layout profiles. Runtime: `engine/src/engine/animation/graph/`; editor: `graph_editor*.rs`, `anim_*` panels. Continued by Tasks 41.5 (scale + IK), 41.6 (locomotion demo) and 41.7 (pipeline root) below. The original plan follows for reference.
**Duration:** ~2 weeks
**Prerequisites:** Task 40

First consumer of the Node Graph Framework.

**What you'll build:**
- `#[derive(AnimationNode)]` proc macro (domain-specific macro built on Task 40 infrastructure)
- Animation graph runtime: evaluates a graph of animation nodes to produce a final pose each frame
- State machine nodes: states as nodes, transitions as directed edges with conditions (parameter thresholds, triggers)
- Blend tree nodes: 1D blend (walk→run by speed parameter), 2D directional blend (8-way movement), additive blending, layered blending
- Parameter nodes: float, bool, trigger — drive transitions and blend weights
- Animation clip nodes: play clip, sample at time, loop/clamp modes
- Animation events: fire callbacks at specific keyframes (e.g., trigger footstep SFX via Task 31 audio)
- Preview in viewport: play animation graph result on selected entity
- Animation graph asset type: save/load graphs, reference from `Animator` ECS component
- Inspector-based authoring remains available for simple cases (single clip playback, basic crossfade)

**What you'll learn:**
- Animation state machine design
- Blend tree evaluation (recursive tree evaluation producing weighted pose)
- Graph compilation for animation (optimization, constant folding)
- Layer-based animation (upper body attack + lower body locomotion)
- How Unreal Animation Blueprints work conceptually

**Key concepts:**
- Pose = array of bone transforms (one per joint in the skeleton)
- Blend = weighted interpolation between two poses (slerp for rotations, lerp for positions)
- State machine: current state + transition rules + parameter evaluation
- Layers: evaluate multiple state machines independently, composite results with masks

```rust
#[derive(AnimationNode)]
#[node(id = "speed_blend", name = "Speed Blend", category = "Locomotion")]
pub struct SpeedBlend {
    #[input(label = "Speed")]
    speed: f32,
    #[input(label = "Walk Clip")]
    walk: PoseInput,
    #[input(label = "Run Clip")]
    run: PoseInput,
    #[output(label = "Result")]
    result: PoseOutput,
}
```

---

---

### Task 41.5: Animation at Scale + IK
**Status:** ✅ **Complete** (2026-09; foot IK live-verified through the Task 41.6 demo recordings). Plan + rulings R1–R15:
[`VULKANO-41.5-ANIMATION-SCALE.md`](https://github.com/nstoilov99/crusty-engine/blob/6b9e008/docs/roadmap/VULKANO-41.5-ANIMATION-SCALE.md).
**Prerequisites:** Task 41

Hundreds of animated characters at frame rate, and IK v1 on top of the
Task 41 graph. Everything that blocked scale sat *around* pose evaluation —
per-entity UBO/descriptor allocation, serial evaluation, no throttling, one
draw per submesh — and each package removed one blocker. IK is a pose
post-process on the retained model space and never touches the graph's
design. Architecture: `docs/ARCHITECTURE.md` ▸ Animation at Scale; gotchas:
`docs/KNOWLEDGE.md` ▸ Animation at Scale Gotchas.

**Commit map**

| Pkg | Commit | What landed |
|---|---|---|
| P0 | `6df6f81` | `--stress-anim N` crowd + `--bench-secs S` baseline capture (writes `.scratch/anim-scale/baseline-N.txt`, auto-exits; Immediate present so frame ms isn't vsync-flattened) |
| P1 | `f2ac605` | Palette SSBO ring — 4 regions vs the 3-slot fence ring (R1), `PaletteRingSync` handshake, flat `palette_base`, VP → per-pass UBO, gbuffer/shadow/thumbnail/preview layouts migrated in one commit; unconditional per-region presence (R2) |
| P2 | `401eaa3` | Two-phase FK: retained `model_space` on `SkeletonInstance` (zero steady-state alloc), phase-2-only re-entry, `socket()` accessor, debug_draw reads model space |
| P3 | `db01c54` | rayon pose evaluation — batched `par_bridge` over step 3 only, per-thread `PoseScratch` in `thread_local`, `evaluating` debug-assert, lifecycle Vec reuse |
| P4 | `823036b` | Update-rate throttling: distance buckets + hysteresis + stagger (`AnimViewInfo`, absent ⇒ full rate), forced-eval list, held pose, stable-base upload gate (R6); off-frustum clamps to slowest instead of freezing (R5) |
| P5 | `7e6afd4` | IK core: two-bone + look-at solvers (pure, unit-tested), `PlanIkChain` from `anim_ik_chain` nodes, `IkTargets`, serial target resolution, model-space writes + descendant re-walk (R7–R10), effector/pole debug draw |
| — | `5d8682e` | Review hardening: fallback-slot guard (`Some`/`None` palette interleave assert), stall warn per episode |
| P6 | `6958f99` | Foot placement: `raycast_filtered` (normal + own-collider exclusion), config on the IK Chain node (R11), pre-IK ray origin + entity-ground-plane pelvis (R12), foot lock via `<chain>_down`/`_up` events, bucket-0 gating + stale-target policy (R13) |
| P7 | `73adfab` | Instanced draws: instance-metadata ring behind the same handshake (growth keeps waiting, R14), batch by (material, submesh, set ptr), visible-prefix per-pass ranges (R15), unskinned meshes on the same path, push constants gone |

**P8 (clip data layout)** — gate closed 2026-09-03: **skipped**. The N=300
capture puts the whole animation system (machine + slot + event ticks,
sampling, IK, two-phase FK) at **0.36 ms avg / 0.45 ms p95** — sampling is
nowhere near hot, so the SoA resample layout stays in the deferred ledger.
Numbers recorded in `.scratch/anim-scale/issues/08-clip-layout.md`.

**Acceptance (§5)** — the correctness half is proven in CI (throttled
play-once fires and plays, crossfade forces eval, event ordering identical
to full rate, forced-eval pin, IK end-to-end + refusals, foot lock/latch
tests). The performance half was measured 2026-09-03 (release, RTX 5080,
forced-Immediate present, 15 s windows, `.scratch/anim-scale/baseline-*.txt`):

| N | frame avg / p95 | anim system | palette upload | draws | evals held |
|---|---|---|---|---|---|
| 1 | 0.30 / 0.42 ms | 0.14 ms | 0.002 ms | 4 | 0 |
| 100 | 1.57 / 1.96 ms | 0.29 ms | 0.068 ms | 4 | 14 |
| 300 | 3.69 / 4.12 ms | 0.36 ms | 0.21 ms | 4 | 113 |

**300 characters ≈ 271 fps — the ≥ 60 fps bar passes 4.5×.** The crowd draws
in 4 calls total (camera + shadow × 2 submeshes, 1050 instances); throttling
holds ~113/300 pose evals per frame at the default camera. Still open: the
live eyeball of the crowd, previews, and the stairs/slope foot-IK demo
(setup steps in `06-foot-placement.md` — graph-driven, nothing to code).
Startup schedule-validation conflict between the P6/P4 PreUpdate readers and
`PhysicsStepSystem` was caught on the first live launch and fixed in
`2f30e1a` (physics step ordered after the anim stack; validation errors now
printed to stderr — `log::` is invisible in game_client).

**Deferred ledger** (plan §6 merged with in-flight deferrals):

- Pose interpolation under throttling + measured global ms budget
  (ABA-style) — v1 holds the last pose on skipped frames.
- Screen-space-size significance: v1 buckets are camera-distance bands (no
  per-entity bounds available main-thread pre-render); shadow frustum is
  not a significance input (the light VP is computed after the system runs
  — off-frustum clamps to the slowest interval instead).
- Leader-pose sharing (identical graph + params share one evaluation).
- FABRIK/CCD N-bone chains; joint limits / preferred bend axes in
  `BoneData` (the pole vector is the only disambiguator in v1).
- Root-motion extraction and entity/collider reconciliation — pelvis
  adjust is cosmetic only, the entity never moves from animation.
- Skeleton/mesh LOD tiers; GPU crowd path (compute skinning / baked
  animation textures) for thousands.
- Clip quantisation; the whole P8 SoA clip layout unless profiling says
  sampling is hot.
- Editor preview/thumbnail paths stay on their push-constant shader —
  deliberate (single-mesh draws, nothing to batch), not a gap.

**Note — motion matching (decided 2026-09-06, not scheduled).** Unreal's
Game Animation Sample mode is feasible on this runtime but is a data problem
first: the sample's 500+ clips are free yet licensed for Unreal Engine
products only (Unreal Engine EULA, not Fab Standard License — no open-source
release found as of 2026-09), and a sparse set (Mixamo) makes motion
matching look worse than a tuned blend space. Prerequisites in order:
inertialization blending (needed for state-machine transitions anyway),
the pose graph — shipped as Task 41.7, so Motion Matching would be one more
pose-source node beside State Machine and Clip on the pipeline canvas — a
Z-up trajectory predictor from the controller, an
import-time feature database (foot pos/vel, hip vel, future trajectory
samples; KD tree or SIMD brute force), the search/switch node with hold
time, and stride/orientation warping (no root motion here). Roughly 3–4
tasks the size of 41.5. Revisit only with a dense locomotion set in hand
(Fab Standard License pack or own capture); research sets (LaFAN1, Bandai
Namco) are non-commercial only.

---

---

### Task 41.6: Locomotion Demo
**Status:** ✅ **Complete** (2026-09-20). Plan + decisions D1–D11:
[`VULKANO-41.6-LOCOMOTION-DEMO.md`](https://github.com/nstoilov99/crusty-engine/blob/6b9e008/docs/roadmap/VULKANO-41.6-LOCOMOTION-DEMO.md);
process rulings in `.scratch/locomotion/spec.md`.
**Prerequisites:** Task 41, 41.5, M6 input layer

A playable third-person character on an offline scene, Game Animation
Sample–style: WASD relative to the camera, Shift to run, Space to jump,
mouse orbit + scroll zoom, real Mixamo Idle / Walk / Run clips through the
existing Blend1d, foot IK with foot lock and pelvis drop on ramps, stairs
and a block field. Runs in editor Play (open
`scenes/locomotion_demo.scene`, F5) and standalone (`--scene
scenes/locomotion_demo.scene`). Architecture: `docs/ARCHITECTURE.md` ▸
Offline character & orbit camera; gotchas: `docs/KNOWLEDGE.md` ▸ Locomotion
& Foot IK Gotchas.

**Commit map** (branch `task-41.6-locomotion-demo`, oldest first)

| Pkg | Commit | What landed |
|---|---|---|
| — | `4dc2948` | Plan doc (D1–D11) |
| — | `23aa1cd` | Motion-matching note under 41.5 (licensing, prerequisites, not scheduled) |
| P1 | `331166f` | Velocity-set controller: `PhysicsWorld` velocity/rotation API + `register_entity` honours `lock_rotation`/`gravity_scale`/CCD, `CharacterMovement`/`PlayerInput`/`OrbitCamera` components + scene serialization, `PlayerInputSystem` (camera-relative input), `CharacterMovementSystem` (accel/decel, ground probe, step assist, orient-to-movement), systems moved to PreUpdate, schedule test in `plugin.rs` |
| P2 | `2ed1094` | `OrbitCameraSystem` (yaw/pitch/zoom, shoulder pivot, boom ray excluding the target body), Camera-entity +X convention, standalone cursor grab + raw mouse feed, Escape toggle |
| P3 | `e135e40` | `CharacterAnimBridgeSystem` (offline `LocalDeriver` onto the rig child), `FootPlacementSystem` excludes the parent's body for rig children |
| P4 | `c037f0f` | `locomotion_demo.scene` (floor, 15°/30° ramps + landings, 8-step stair, 3×3 block field, player capsule + rig child + orbit camera), `locomotion_demo.animgraph` (`foot_ik` variable, `foot_l`/`foot_r` IK Chain nodes, thresholds = controller speeds), `--scene` for standalone, disk-loading tests |
| R1 | `e8a0dbc` | Opus review fixes: ground follow (slope + snap), step-probe height, `jump_hold`, capsule dims from the collider, grab counted only on success |
| P0 | `8bfd195` | `.gitignore` for raw FBX import sources |
| P0 | `149efed` | `animation_only` + `copy_source` import settings (dialog + `--import-anim` CLI), by-name clip remap at arm time (`ClipSet::armed_for`, memoised), footfall event tool (`animation/footfall.rs`) |
| P0 | `bb63101` | Real Mixamo Idle / Idle_1 / Walking / Running clips with authored footfall events; graph clip references swapped |
| P0 | `c50d13a` | Headless test: the demo rig arms and poses on the real skeleton |
| R2 | `fdf7cde` | Rig faces forward (180° yaw on the rig child), knee-side IK pole, ride slopes ahead, sustained step lift to the step top, snap dead band |
| P6 | `127100e` | Foot IK conform-by-terrain-delta (`IkGoal::Offset` on the pre-pelvis tip), optional pole built from the current knee, lock on `FootState` with reach guard + 0.1 s release blend, footfall alternation, `PhysicsWorld::present` interpolation + `body_position`, `set_timestep` drives `integration_parameters.dt`, fixed-dt corrections |
| P7 | `d2ac995` | Zero-friction colliders use the `Min` combine rule; keep gravity on flat contact (`vel.z.min(0)`) |
| P7 | `f0307ec` | `PhysicsWorld::set_friction`; grip while standing, frictionless while moving |
| P7 | `6bf0fa0` | Standing = intent (`grounded && !has_input`); no ground snap while standing |
| — | `943bd79` | Reflection-driven Inspector note under Task 54 |
| P8 | `2855d9a` | Inspector sections for Character Movement / Player Input / Orbit Camera, Add/Remove, play-mode status line; `jump_speed` → `jump_height` (`jump_velocity(h, g)`), `standing_friction` field, presence bits widened to `u32` |
| P6 | `b37a9e7` | Release a foot lock when the machine leaves the planting state (`FootState.lock_state`) |

**What shipped.** Four gameplay systems registered by `ClientGamePlugin`
(`PlayerInputSystem` → `CharacterMovementSystem` →
`CharacterAnimBridgeSystem` in PreUpdate, `OrbitCameraSystem` in Update);
a velocity-set dynamic-capsule controller (authoritative-pose probe, slope
projection, snap with dead band, sustained step lift, jump as apex height,
friction switched by intent with the `Min` combine rule for zero-friction
colliders); physics presentation interpolation; the rig-as-child contract;
foot IK v2 (terrain-delta goals, current-pose knee pole, foot lock latched
on `_down` and released on `_up` / reach failure / state change); real
clips through animation-only import + by-name remap + the footfall tool;
the demo scene and graph; `--scene` and `--import-anim` CLI flags;
Inspector sections for the three gameplay components.

**Acceptance (plan §5)** — live verification by the user in recordings,
2026-09-08 → 2026-09-20 (three investigation rounds fed P6/P7; the
2026-09-20 screenshot fed `b37a9e7`):

| §5 item | Result |
|---|---|
| Editor Play: Idle, WASD walk, Shift run, mouse orbit, scroll zoom, Escape/F1 release, faces movement direction | ✅ verified live (controller, camera, idle/walk/run) |
| Space jumps | exercised in play, **not formally verified** (no jump/fall/land clips — see ledger) |
| Standalone `--scene` behaves identically | launch path shipped and tested (`arg_value`, scene load); not separately signed off in the recordings |
| Feet plant on the 15°/30° ramps and each stair tread with pelvis drop | ✅ verified live after P6/P7/`b37a9e7` (stairs, ramps) |
| Feet plant on the block field; `foot_ik = 0` comparison | **not formally verified** |
| No visible foot sliding on the flat | ✅ verified live as part of idle/walk/run |
| Clean schedule validation in both hosts; engine + game_client tests green | ✅ editor launched live; `plugin.rs` schedule test + per-ticket gates green (game_client 66, engine suites per ticket) |

**Review notes.** Opus read-only review of P1–P4 (2026-09-06): verdict
sound, no Z-up / quaternion / schedule errors; five fixes landed in
`e8a0dbc` (step-probe window missed the 0.15 m risers, no ground following,
jump vs fixed-rate probe, capsule dims from the collider, grab bookkeeping).
Three Codex gpt-6-astra investigation rounds on the user's recordings
(`.scratch/locomotion/video2/astra{,2,3}.txt`): rounds 1–2 (2026-09-14)
diagnosed sticky feet / knee break as full-weight pinning to the ray
contact every frame, doubled walk plants, un-interpolated 60 Hz sync and
render-dt corrections → P6; round 3 diagnosed the stair-edge pin as
Rapier's Average friction combine → P7.

**Deferred ledger**

- Jump / fall / land clips (Jump still plays a placeholder; the jump item
  is why §5 is not fully signed off).
- Strafe blend axis — Blend1d Direction stays unused (no strafe clips).
- Entity picker for `OrbitCamera.target` and per-property Inspector undo →
  Task 54 reflection-driven Inspector (the sections mirror `edit_collider`:
  direct writes + `mark_dirty`, Clear included).
- FK/IK split so the ground rays sample *this* frame's foot: rays start
  from the last evaluation's animated foot, so at a stair edge the target
  is one frame on the wrong tread.
- Evaluate the walk clip's uneven plant spacing (R 0.042 / L 0.383 in a
  0.967 s cycle after alternation).
- Kinematic character controller or a smaller capsule for narrow treads
  (radius 0.4 vs 0.3 m treads is a permanent edge balance).
- Per-fixed-step control corrections (the controller runs per render
  frame and writes fixed-dt-scaled velocities).
- Pelvis drop cap when only one foot is low (drop follows the lowest foot
  today).
- Port the real clips to `character.animgraph` for the net player (the
  user's working tree carries uncommitted edits to that file).

---

---

### Task 41.7: Animation Pipeline Root
**Status:** ✅ **Complete** (2026-09-21) — test-proven; the user's live
check (demo parity, the `aim` layer, the crowd bench) is still pending,
see Acceptance. Plan + decisions D1–D7, U1–U5:
[`VULKANO-41.7-ANIM-PIPELINE-ROOT.md`](https://github.com/nstoilov99/crusty-engine/blob/6b9e008/docs/roadmap/VULKANO-41.7-ANIM-PIPELINE-ROOT.md);
process rulings R1–R36 + review notes in `.scratch/pipeline/spec.md`.
**Prerequisites:** Task 41, 41.5, 41.6 (the demo graph is the migration fixture)

The `.animgraph` root becomes a constrained pose graph in the Unreal
AnimGraph shape (decided 2026-09-06): the state machine is one node on a
**pipeline canvas** that assembles the final pose — pose sources
(State Machine, Clip) → Layered Blend Per Bone / Play Once overlays → IK
Chain tail → Output Pose. Slots and IK chains stop being loose nodes beside
the states; per-bone layering (combat casts over locomotion) is the payoff.
Both node families share one flat document (regions cannot nest) and are
partitioned by type into two canvas scopes. Architecture:
`docs/ARCHITECTURE.md` ▸ Animation Pipeline; gotchas: `docs/KNOWLEDGE.md`
▸ Animation Pipeline Gotchas.

**Commit map** (branch `task-41.7-anim-pipeline-root`, oldest first)

| Pkg | Commit | What landed |
|---|---|---|
| P0 | `78697e8` | Plan draft v0 |
| P0 | `17570a4` | Plan v1 — Codex/Astra round 1: warnings channel, event ownership, seven packages |
| P0 | `9e423bf` | Plan v2 — Codex/Astra round 2: event/foot-lock contract, structural upgrade trigger, user decisions U1–U5 |
| P1 | `4cde025` | Schema, registry and compiler: container v4 + annotation `family`, `pipeline.rs` (node set, plan types, `assemble` walk, D3 refusals, `Compiled` warnings channel), `upgrade_pipeline_root` (pure, unwired), union + subset registries, fixture and refusal tests |
| — | `f06b713` | Preview keeps the bone-mismatch diagnosis under by-name remap (two preview tests failing on main since `149efed`) |
| P2 | `b1a8471` | Runtime + activation: `PipelineState` evaluator (allocation contract, `level`), `extra_machines`, `RootClipClock`, `arm_masks`, `slot_order` / `ik_order`, event contract U1 (clear once, append per source), foot-lock rule (b), upgrade wired at the three load sites, golden parity + foot-lock acceptance tests |
| P3 | `5fa8535` | Layered blend per bone acceptance (clamp, half weight, missing channels, `include_root`, roots union), root clips, masked Play Once; preview evaluator shares `PipelineState`, `Mirror::of_runtime` (+ `slot`), masks armed per skeleton |
| P4 | `b840934` | Editor scopes: `CanvasScope`, one visibility predicate family, per-scope views, breadcrumb / double-click / PageUp / PageDown, palette subsets, split-paste, annotation family tags |
| P5 | `4f8ad99` | Editor authoring: `compile_report` + `applied_order`, header chips, Details rows, warning rendering, `anchor_pipeline_refusal` (+ the missing IK arm), F8 scope switch, v4 new-document template |
| P6 | `d2bfc91` | Shipped graphs saved as pipeline roots by the writer test; demo Layer `Idle_1` on `mixamorig:Spine` behind `aim` (U5 stand-in) |
| R | `0c354da` | Opus review fixes: `PlanPipeline::compiled` (F1), preview arms on any bone overlap (F2) |
| P7 | — | Close-out docs (this entry) |

**What shipped.** Pipeline node set (`anim_pipe_machine`, `anim_clip` as
a root source, `anim_pipe_layer`, `anim_play_once` / `anim_ik_chain` with
Pose pins, `anim_pipe_output`) in the same flat document, partitioned by
type; separate machine and pipeline compilers with D3 refusals and a
warnings channel; `PlanPipeline` (wire-ordered slots / chains, symbolic
masks resolved at arm); one shared `PipelineState` evaluator (runner and
preview) with the scratch allocation contract, extra machines, root clip
clocks; the event-ownership contract and foot-lock rule (b); structural
v3→v4 upgrade at the three load sites; editor `CanvasScope` with one
visibility predicate, breadcrumb navigation, palette subsets, split-paste,
header chips, Details rows, anchored warnings and IK refusals; the three
shipped graphs re-saved as pipeline roots and the demo's upper-body Layer.

**Accepted decisions (2026-09-21)**

- **U1** Masked overlays never suppress base events nor touch foot locks;
  whole-body overlays suppress by `1 − weight` and release foot locks on
  start (markers carry no owning bone).
- **U2** Host IK chains run before lifted nested chains; the legacy global
  node-id interleave is not preserved (no shipped content nests).
- **U3** Root clips always loop (no `loop` prop).
- **U4** v1 requires an inline State Machine (`inline_machine: usize`;
  pure-clip documents deferred).
- **U5** Demo layer clip: a user-supplied upper-body clip, else `Idle_1`
  masked to `mixamorig:Spine` — the stand-in shipped, no cast clip was
  supplied.

**Acceptance (plan §5)**

| §5 item | Result |
|---|---|
| Opening any shipped animgraph shows `State Machine → … → Output Pose`; double-click enters the machine, breadcrumb returns; saving writes v4; reopening is stable | test-proven (`the_shipped_graphs_are_saved_pipeline_root_documents`: no re-upgrade, disk == canonical serialization; scope / navigation / template tests); **live check pending** |
| Golden parity: migrated documents animate bit-identically; the demo character looks the same live | test-proven per tick against the legacy evaluator (`assert_legacy_frame`: demo graph 120 ticks on the real rig + synthetic slot / nested fixtures); **live look pending** |
| Layer `Idle_1` on the spine at `aim = 1` holds the upper body while the legs walk, `aim = 0` restores; a masked Play Once on the arms keeps foot locks working | test-proven (`the_demo_layer_moves_the_spine_subtree_and_nothing_below_it`, masked-cast / whole-body lock tests); **live `aim` check pending**; no cast clip supplied → cast deferred |
| Every D3 refusal anchors on its node in the pipeline scope; IK refusals anchor; warnings render | test-proven (`pipeline_refusals_and_warnings_anchor_to_their_node`, `warnings_anchor_and_chips_read_the_applied_order`); paint not eyeballed |
| `--stress-anim 300` within 5 % of the 41.5 numbers on the migrated bench graph | **not run** — the user's crowd bench is pending |
| Engine + client tests green; both hosts launch with a clean schedule | per-package gates green (no new systems); live launch pending |

Live check commands: `cargo run -p game_client --features editor` → open
`scenes/locomotion_demo.scene` → F5 (walk, jump, die; raise `aim` to 1 in
the graph tab's Variables panel), `cargo run -p game_client -- --scene
scenes/locomotion_demo.scene`, and `--stress-anim 300` on
`character.animgraph`.

**Review notes.** Two Codex/Astra rounds on the plan
(`.scratch/pipeline/astra{1,2}.out`) fed v1 and v2: round 1 resolved
scope-as-filter with a centralised predicate, lifting kept with provenance,
chained Play Once nodes, local-space-only layering, one inline machine,
root clips, migrated-node re-layout, and named masked-event × foot-lock
semantics the riskiest item; round 2 produced the event-ownership /
foot-lock contract, the structural (not version) upgrade trigger and the
U1–U5 decision list. One Opus code review of P1–P5 after P6: **F1** fixed
(`PlanPipeline::compiled` — the R13 index-order fallback was reachable from
a compiled plan whose IK chains were all unreachable), **F2** fixed (the
preview refused to arm clips with partial bone coverage; Mixamo fingertip
bones), **F3** wording (parity is proven by the per-tick
`assert_legacy_frame` comparison, not by the v3-vs-upgraded halves, which
share a code path by R2), **F4–F7** noted, not fixed (F5 / F6 are nits in
the deferred ledger; F7: runtime `disabled` strings carry a `"{graph}: "`
prefix the anchor arms do not strip).

**Deferred ledger** (plan non-goals merged with in-flight deferrals)
- Plugin-staged resources (`GraphPlanCache`, `CurveCache`, `GraphLogSink`)
  are drained into the startup world only; `fresh_scene_world` (scene tabs)
  lacks them, so graph scripting in a tab-opened scene likely never runs —
  found while fixing the 41.7 editor T-pose (animation caches now inserted
  per world). Fix by installing plugin resources on every fresh world.

- Additive layers; mesh-space (component-space) blending — local-space
  layering of the spine inherits the base's pelvis orientation until real
  casts show it matters.
- Per-bone weight falloff curves on masks; multiple overlay channels
  (one Play Once channel in v1); cached-pose nodes; arbitrary DAGs with
  fan-out.
- `loop` on root clips (U3); pure-clip documents without an inline State
  Machine (U4 — needs absent-machine sentinels in foot locking and the
  preview mirror).
- Forbidding nested documents' lifted slots / chains (kept for compat with
  provenance + warning; D3.7).
- Owning-bone event markers, so a masked overlay could honestly silence
  the base events its mask covers.
- A masked Play Once cast in the demo (U5: no clip supplied; the demo
  compiles with `slots = []`).
- Per-scope bookmarks (`Ctrl+B` is per tab — a bookmark taken on one canvas
  restores a view on the other); persisted machine-scope view (session-only
  today).
- Nested pipeline machines have no readout in the preview strip
  (`state_label` / `time()` / `snapshot()` read the inline machine only).
- Anchoring runtime refusals: arm-time `disabled` strings carry the
  `"{graph}: "` prefix (F7); only compile messages and the preview's
  `status` anchor today.
- Review nits F5 / F6.
- `*.animgraph -text` in `.gitattributes` (ron writes the platform newline;
  the disk-equality test normalises CRLF meanwhile — R35).
- Motion Matching as another pose-source node (see the note under 41.5).

---

---

### Task 45-A: Graph Execution Core (Visual Scripting v1)
**Status:** ✅ **Complete** (2026-08-11). Plan + rulings:
[`VULKANO-45A-GRAPH-EXECUTION-CORE.md`](https://github.com/nstoilov99/crusty-engine/blob/6b9e008/docs/roadmap/VULKANO-45A-GRAPH-EXECUTION-CORE.md).

Graphs run. A `.graph` on an entity executes Blueprint-style — events, exec
control flow, lazily-pulled pure data chains, per-graph variables, latents
that suspend across frames — with execution visible in the editor. The
interpreter is engine-independent and deterministic, so the same code can
later compile into the SpacetimeDB module (D8, the M6 insurance policy
applied to scripting).

**Commit map**

| Pkg | Commit | What landed |
|---|---|---|
| P1 | `45b4871` | Int(i32)/String/Array pin types, `DocDescriptors` resolver, `graph_input`/`graph_output`, `VarDecl` + container v1→v2 migration, data-cycle validation, `NodeInst.title` |
| P2 | `dbc667f` | `node_graph_types` extraction (wasm-clean), `node_graph_exec` interpreter, 5-stage compile, execution threads + budget + phased event queue, determinism test |
| P3 | `72b05d0` | Exec fan-in ruling, 46-node std library, entered-pin tracking, per-node state |
| P4 | `f120d40` | Latent machinery: suspend-time continuation, `EventPhase::Latent` drain, `Delay`, mid-wait serialization |
| P5 | `902431d` | `GraphScriptingPlugin` (feature-gated, strips from exports), `GraphRunner` + 4 persistence seams, `GraphPlanCache`, effect application + spawn-alias binding |
| P6a | `f1169bc` | Int/String inline field widgets, Array read-only chip, reserved config-row gap |
| P6b | `a235dcb` | Variables model: 5 undoable edits, no-coercion retype, per-gesture coalescing |
| P6c | `e4a16dc` | Variables panel, config-row band via `band_y`/`node_h`, Alt+V |
| P7 | `7b34a0d` | `TraceSink` generic (zero-cost `NoTrace`), `GraphTrace` ring, plan→doc mapping, wire pulse + node rings + value hover |
| P8a | `1991247` | `curve_asset` crate (time-scaled CR Hermite), `AssetType::Curve`, Timeline node, `CurveCache` shared by compiler + runtime |
| P8b | `5a452c9` | Curve editor tab (`Canvas` plot, `CurveEditStack`, atomic save), `DocResolvers` curve wiring, `CurveChanged` hot-reload |
| P9 | `6fb90bc` | Showcase demo verbatim, acceptance sweep, docs, close-out |
| Review | _(this commit)_ | Full-arc adversarial review pass: 8 findings — plan-cache invalidation on save, wholesale graph invalidation, exec-output fan-out validation, graph-spawned physics registration, visible disable reasons, per-tick runner config, latent resume pulse |

**Acceptance** — every plan line, with what proves it:

| Plan line | Evidence |
|---|---|
| Headless fixture: Branch + ForLoop + variables + subgraph → expected effect stream | `walking_skeleton::the_acceptance_fixture_runs_branch_loop_variables_and_a_subgraph` (P9) |
| Determinism test green | `walking_skeleton::determinism_holds_across_runs` (P2) |
| Budget kills an infinite WhileLoop with a reported error | `budget_kills_a_runaway_loop` + `budget_kills_a_runaway_and_names_the_node` (P2) |
| Demo graph: BeginPlay spawns prefabs in a ForLoop, Tick moves one via Timeline, Delay chains fire | `acceptance::the_committed_demo_shows_all_three_behaviours` over the committed `runner_demo.graph` + `duck_hop.curve` + `graph_cube.prefab` (P9) |
| …all visible via execution pulse | `trace.rs` suite + `graph_editor_crusty::a_pulse_resolves_through_reroutes` (P7) |
| play → stop → play restarts cleanly | `acceptance::stopping_and_replaying_refires_begin_play_exactly_once` (P5) |
| Editor authors all of it without touching RON | typed constants `graph_editor_crusty::int_and_string_are_editable_arrays_are_not` (P6a); variables `graph_variables_tests` (9 tests, P6b); wire-drag create `graph_palette::auto_connect_picks_the_type_then_the_closest_name` (P7) |
| Realm gate: a `Server` graph on a client errors visibly and does not run | `acceptance::the_realm_gate_refuses_a_server_graph_on_a_client` (P5) |
| Portability (D8) | CI checks `node_graph_types` / `node_graph_exec` / `curve_asset` standalone **and** for `wasm32-unknown-unknown` (P9) |
| All Task 40 gates hold | tests, clippy (no new warnings), `lint_design.sh`, both builds — every package |

**Deferred ledger.** Everything the arc deliberately left, in one place.
Items marked **45.5** are already in that task's backlog; the rest need a
home when the owning task is scheduled.

*Owned by Task 45.5 (Node Graph Editor v2)*
- Flow bubbles, watch chips, PAUSED state and tinted taken-path rendering —
  45-A P7 ships the trace *data* and basic pulse/value hover only (addendum
  ruling 11).
- Persisted breakpoints in the graph sidecar.
- Per-instance subgraph inspection: an inlined subgraph lights its *host*
  node whole; stepping into one instance of it is 45.5.
- Collapse-to-subgraph inner wiring UI, and node rename via `NodeInst.title`
  + F2 — 45-A ships the schema field and the compiler splicing, not the UI.

*Owned by Task 45 (Visual Scripting tail)*
- Broader gameplay node API beyond the 46-node starter library.
- `event_custom` cross-entity targeting — v1 is same-entity only (resolved
  question 3); an explicit target pin is the follow-up.
- **`event_input_action` Pressed/Released split.** The GS-1 mockup draws the
  Input node with two exec outputs; the shipped descriptor has one, and the
  runner delivers it on `just_pressed` (the predicate `PlayerInputSystem`
  uses for jump). Held and released are therefore unreachable from a graph.
  Adding the second output is a descriptor change — saved graphs reference
  the current shape — so it wants a `type_version` bump with a migration,
  which is why the delivery fix kept the shipped shape. A payload pin
  carrying the action's analog value belongs in the same change.

*Owned by Task 41 (Animation)*
- **Timeline/Delay coupling**: both are latents on one activation, so a
  Timeline cannot run *while* a Delay on the same activation waits. Blueprint
  decouples them with per-node timelines driven independently of exec flow;
  that decoupling is Task 41's, together with growing the `.curve` editor
  (which 45-A shipped deliberately basic).

*Closed by the review pass (kept for the record)*
- Exec output fan-out is now a validation error (`ExecOutputFanOut`), the
  compiler asserts single-target, and the editor's connect gesture replaces an
  occupied exec output's wire.
- The latent resume edge now pulses on the tick the activation wakes
  (`Activation::resume_edge`), so a resuming `Delay` no longer reads as a
  graph that started by itself.

*Unowned — schedule with whichever task next touches the area*
- **Plan-cache invalidation is wholesale** (review finding 2): any graph or
  curve edit drops *every* compiled plan, because the cache does not track the
  reference tree. Correct and cheap at authoring cadence; a project with
  hundreds of graphs and a hot-reload loop would want a real dependency index
  (`GraphPlanCache` keyed by path → the set of plans that inlined it).
- **`GraphScriptRunnerSystem`'s declared access understates its writes**
  (review finding 8): it spawns/despawns, writes `Name`/`EntityGuid`/physics
  components on spawn, and writes `PhysicsWorld`. Safe under the sequential
  executor; **a prerequisite for the parallel executor (Task 58)** is a
  structural-access bit on `SystemDescriptor`, since neither `exclusive()` nor
  the current per-type declarations can express it. Documented at the
  descriptor. *Fixed in M12.6: `SystemDescriptor::structural()`.*
- **Graph-spawned physics needs the Rapier plugin to actually move**
  (review finding 4 residual): the runner registers a spawned body with
  `PhysicsWorld` whenever that resource exists, but *stepping* is the Rapier
  plugin's system — with the plugin off, a spawned rigid body is registered
  and inert. Consistent with every other body in that configuration, and worth
  a Plugin Manager note when 39.8's warnings are next revisited.
- **Array literal editing**: `ForEach` runs and arrays flow through pins, but
  editing an array *constant* on the canvas is not authorable — the inline
  cell is a read-only chip (plan D6 note).
- **Docked-undo focus quirk**: per-file editors claim Undo/Redo only while
  their tab is the focused tab of the *main* dock; a float window owns its
  own keyboard. Consistent between graph and curve editors, but it means the
  Edit menu's labels follow dock focus rather than last-edited document.
- **Config-band label alignment across nodes**: config rows are aligned
  within a node (`band_y`), not across neighbouring nodes, so two adjacent
  nodes with different config counts have visually unrelated first pin rows.
- **Severity badge rendering**: P1 added `ErrorSeverity` and the anchor
  taxonomy; warnings and errors still render with the same badge treatment.
- **Curve editor visual verification (45-A P8b)**: the three review
  screenshots (curve editor with `duck_hop.curve`, a key selected, a Timeline
  node showing its track pins) could not be captured — the workstation locked
  mid-session and GDI capture needs an unlocked desktop. Substituted by two
  independent code reviews with fixes applied; a manual pass is queued.

---

## M11: Green `main` and the verification harness

### M11.1 Green `main` and required checks
**Status:** ✅ **Complete** (2026-11-28),
[#17](https://github.com/nstoilov99/crusty-engine/pull/17). Proven by the
full local gate on Ubuntu and by all four jobs passing on #17; the
missing-app skip is proven by test only (see the acceptance table).

**Goal:** every check on `main` passes, and the checks that matter block a
merge.

**What the roadmap said and what was true.** The roadmap listed three clippy
files, a Windows-only editor test and three `windows_sys` files to gate.
Checked against `f863aee`:

- Clippy had nine sites in eight files. CI stops at the first crate that
  fails, so its log only ever showed `crusty-gui`.
- The editor test failed on Linux too. Commit `96fb571` pinned
  `serialize_graph` to LF and converted the fixtures in
  `crates/node_graph_types/src/fixtures`, but the three graphs under
  `content/graphs` were still CRLF. Only Windows ran the editor tests, so
  only Windows showed it.
- The three `windows_sys` files were already gated and the editor already
  built on Linux. Only the CI steps were missing.

**Commit map** (branch `m11-1-green-main`, oldest first)

| Pkg | Commit | What landed |
|---|---|---|
| 1 | `fix: clear clippy 1.100 lints on both feature sets` | `chunks_exact_to_as_chunks` (4 files, one of them Windows-only), `drain_collect`, `needless_range_loop`, and `cfg(target_os = "windows")` on two `Command` imports |
| 2 | `fix(content): convert the committed graphs to LF` | `runner_demo.graph` (the file the test reads), plus `demo.graph` and `lib/calc.subgraph`, the only other tracked files with CRLF. Line endings only: `git diff --ignore-cr-at-eol` is empty |
| 3 | `ci: build, test and lint the editor feature on Linux` | Three steps in the Linux job, in the Windows job's order |
| 4 | `ci: skip AI review when the Claude app is not installed` | The same `preflight` step in `ai-review.yml` and `ai-fix.yml`; `docs/ai-review-setup.md` |
| 5 | `build: pin the Rust toolchain to 1.100.1` | `rust-toolchain.toml`; CI runs `rustup toolchain install`, which reads it; the cargo cache key includes the file's hash |
| 6 | `ci: review PRs that change ai-review.yml with the workflow token` | A branch in `ai-review.yml`'s `preflight`, and `github_token` on the review step |
| 7 | `ci: apply the AI review findings` | The probe no longer revokes the token; comments and docs say how the two `preflight` copies differ |
| 8 | `ci: move the Claude app probe into one script` | `.github/scripts/claude-app-probe.sh`, called by both `preflight` jobs after a sparse checkout; the output is renamed `use_workflow_token` |

**Decisions**

- **D1. Fix each lint the way clippy suggests.** Rejected: `#[allow]`, which
  hides the same lint in new code.
- **D2. Convert the graphs, do not loosen the test.** Rejected: comparing
  modulo line endings, which weakens a byte-for-byte claim and leaves files
  the editor rewrites on the next save.
- **D3. Editor steps go in the existing Linux job.** Rejected: a separate
  job, which adds a fifth check name and a second cold build.
- **D4. AI review skips on a probe, and the probe fails open.** The workflow
  token cannot ask GitHub whether an app is installed. `preflight` requests
  the app token the way `anthropics/claude-code-action` does and skips only
  on HTTP 401 with a message that contains "not installed". Every other
  answer runs the jobs, so an outage or an expired secret still shows as a
  failed check. A token it is given is never read and expires within the
  hour (it was revoked at first; see the review notes). Rejected: a
  repository variable `AI_REVIEW` (a second manual switch that would have
  turned working review off at merge until the owner set it), and
  `continue-on-error` on the action (turns every failure green). Cost: the
  endpoint is not documented; if it changes, the probe runs the jobs and
  behaviour is as before this task.
- **D5. Both workflows get the probe.** The fixer runs the same action and
  fails the same way when a Codex review triggers it. The probe is one
  script, `.github/scripts/claude-app-probe.sh`; each `preflight` checks
  out that directory and runs it. It was first repeated inline to save the
  checkout, and the two copies had drifted within the PR (see the review
  notes).
- **D6. Pin the toolchain, outside the listed scope.** Five of the nine
  lint sites came from one lint that clippy added in 1.98
  (`chunks_exact_to_as_chunks`), and CI had already moved from 1.100.0 to
  1.100.1 between two runs. With required checks, a floating `stable` can
  block every merge on a release day. The version is written only in
  `rust-toolchain.toml`. It is its own commit so the owner can drop it.
- **D7. A PR that changes `ai-review.yml` is reviewed with the workflow
  token.** Asked for by the owner on #17, after its Claude reviewers ended
  green without reviewing. The Claude app gives no token to a workflow file
  that differs from the default branch. `preflight` already sees that
  answer, so it sets `use_workflow_token` and the review step passes
  `github.token` to the action, which then skips the app. Cost: those
  comments come from `github-actions[bot]`, and events made with that token
  start no workflow, so the fixer does not run for them. Nothing is opened
  up: on a `pull_request` event the workflow file already comes from the
  PR, and a fork gets neither the secret nor a write token. Rejected:
  always passing `github.token` (no PR's review would start the fixer), and
  the same fallback in `ai-fix.yml` (its pushes would not start CI).

The owner did not answer the two plan questions (D4 and D6) within the 15
minutes they set, so a council decided them: Claude Opus 5.5 and Claude
Fable 5.2 chose the probe, GPT Sol chose the variable; all three chose the
pin.

**Acceptance**

| Item | Verified live | Proven by tests | Not run |
|---|---|---|---|
| Windows, Linux, wasm32 and design-lint jobs green on `main` | All four jobs pass on #17 at `81ccb67` (run 46123212058), on rustc 1.100.1 installed from `rust-toolchain.toml`. Both Windows clippy steps ran and passed. Locally on Ubuntu 24.04: `bash scripts/ci_local.sh` passes | Linux: 2,355 pass, 0 fail, 46 ignored. Windows: 2,356 pass, 0 fail, 46 ignored. Both feature sets. `variable_groups_are_metadata_and_round_trip` passes on both | The jobs on `main` itself, until #17 merges |
| The Linux job builds, tests and lints `--features editor` | The three steps pass in the Linux job of the same run | | |
| A PR without the Claude GitHub App shows no failed check | | The `preflight` step from both workflow files, run under `bash -e` and `bash -eo pipefail` against eight responses (no secret, no OIDC token, installed, not installed, workflow validation, other 401, 502, network failure): all as expected. Run again on the shared script, as each workflow calls it, under plain `bash` as well: 48 of 48 | Live. The app is installed, and the app refuses #17 because it changes `ai-review.yml`, so neither the skip nor the plain installed path can run on it |
| A PR that changes `ai-review.yml` is still reviewed (D7, added on the PR) | On #17 at `719b622` (run 46153404435): `preflight` printed "reviewing with the workflow token", and both reviewers ran and posted six inline comments as `github-actions[bot]` | The workflow-validation response sets `use_workflow_token=true` only when the script is called the way `ai-review.yml` calls it | |
| The PR lists the four check names | Listed in #17's description, `ROADMAP.md` ▸ Owner actions and `docs/ai-review-setup.md` step 7 | | |

**Review notes.** An independent review of the finished diff found no
defect in the Rust or workflow changes and scored it 8/10. Its five findings
were all in the docs or the cache key and are fixed: a CRLF-finding recipe
that also listed binary files, an overstated pipette follow-up, the cache
key ignoring the toolchain version, the PR number (a guess when written,
since confirmed), and the stale "Where we are" row (in the ledger). The council's read-only challenge of the plan found five
errors, all fixed before the first package: the local compiler was 1.100.0
while CI ran 1.100.1; the `@stable` installs were four in two workflows, not
three workflows; the failing test reads one graph, not three; the cargo
cache has never been saved on `main`, because `actions/cache` saves only
when a job succeeds; and `docs/ARCHITECTURE.md` had no reason to change.

**AI review on the PR.** Codex reported no findings. The two Claude
reviewers, once D7 let them run, reviewed twice. The second round had no
correctness findings and two design findings, both taken: the probe moved
into one script (the design reviewer's first-round finding, declined then,
and raised again once the copies needed a rule in `KNOWLEDGE.md` to stay
in step), and the output was renamed from `workflow_token`, which read as
if it carried a token. The first round posted six comments. Fixed: the stale
"gets no Claude review" gotcha (both reviewers), the setup doc not
describing the workflow-token case, the two "the same step" comments that
were no longer true, and the probe revoking the token it was given (if the
exchange ever handed out one token per installation, revoking it would
break the review job seconds later; the path has never run live, and the
token expires by itself). Dismissed: dropping `CARGO_INCREMENTAL: 0` from `ai-fix.yml` (the fixer restores the
Linux job's cache, and cargo keeps separate artifacts for each setting, so
it would rebuild every workspace crate; checked locally).

**Deferred ledger**

- **Job time with no cache.** On #17's first run the Windows job took 76
  minutes and the Linux job 32 (both feature sets, nothing cached). Both
  saved a cache at the end. A PR that
  changes `Cargo.lock` or `rust-toolchain.toml` starts cold again, so a
  required check can take over an hour. M12.2 shrinks the dev profile.
- **Linux cannot check `cfg(windows)` code.** One lint site was found by
  search (`editor/desktop_sampler.rs`); the Windows job then confirmed there
  were no others. The next toolchain upgrade needs the Windows job to say
  the same.
- **`unused dependency typetag`** is a cargo warning on every build. M12.1
  removes it.
- **Toolchain upgrades are manual.** Change `channel` in
  `rust-toolchain.toml` in a PR that also fixes the new lints.
- **The missing-app skip is unproven live.** The first PR opened after an
  uninstall would show it.
- **The probe's plain "installed" answer (HTTP 200) is unproven live.** The
  first PR after #17 that leaves `ai-review.yml` alone shows it: `preflight`
  prints no notice and the reviewers comment as `claude[bot]`.
- **The pipette on Linux.** `drive_eyedropper` is a no-op off Windows, but
  the colour picker can still arm it; it then never picks, and Escape or
  right-click cancels. Not checked in a running editor.
- **`ROADMAP.md` ▸ Where we are still says `main` is red.** That table is
  the audit's record and outside this task's row and section; the owner may
  want to date it.
- **`docs/ai-review-setup.md` step 7** now says to leave required approvals
  at 0, because GitHub does not let an author approve their own PR and
  agents open PRs under the owner's account. The owner may prefer a second
  account or a bot instead.

### M11.2 Surfaceless offscreen mode and frame capture
**Status:** ✅ **Complete** (2026-11-30),
[#19](https://github.com/nstoilov99/crusty-engine/pull/19). Verified live on
Ubuntu with lavapipe in both builds, and by the full local gate. Running it
on Windows is not proven: the hosted Windows runner has no Vulkan driver, and
M11.5 owns that proof.

**Goal:** the client and the editor start, simulate and render with no
window and no swapchain, deterministically, and write frames to disk.

**What the roadmap said and what was true.** Checked against `1b85b92`:

- Device creation needed a surface and `khr_swapchain`, as written. So did
  `DeferredRenderer::new`: two of its render passes end in `PresentSrc`,
  which only exists with `khr_swapchain`.
- The render thread already accepted "no swapchain", and then dropped every
  frame.
- `WorldStreamer` had the 1 ms budget and the IO worker, as written, and a
  cap of two requests in flight.
- The two render-thread tests had never run. They asked for `khr_swapchain`
  on an instance with no surface extension, device creation failed, and each
  printed "skipping" and passed. They now run on a surfaceless device.
- Draws were sorted by the address of the material's descriptor set, which
  differs between runs.
- `RenderCounters` never left the render thread.
- The editor ignored `--scene`, and the tracked dock layout opens a graph
  tab over the viewport.
- The existing renderer is clean under the validation layer on lavapipe: no
  error and no warning in any run. Nothing had to be fixed for `--validate`.

**Commit map**

| # | Commit | Package |
|---|---|---|
| 0 | `10486c2` | Claim M11 for M11.2 |
| 1 | `cfaf2c3` | One counting allocator; `gpu_memory_bytes`; UI memory counted; ring sizes independent of the driver |
| 2 | `e941bdd` | The headless mode itself: surfaceless device, offscreen render thread, fixed time, seed, synchronous loading, user files, `--headless` and `--validate` in both builds, and the tests |
| 3 | `d835a0b` | CI installs the validation layer and forbids skipping the headless tests on Linux |
| 4 | `54313d0` | Close-out docs |
| 5 | `1b71f6d` | Review round 1, by the repository's fixer |
| 6 | `fc8849b` | Review round 2 |
| 7 | `f183f71` | Review round 3, by the repository's fixer |
| 8 | this commit | Round 4: join the thumbnail worker; the `utils::clock` module comment; the record of rounds 2 to 4 |

The plan listed eight packages. They became three code commits because the
allocator change and the headless wiring meet in the same files
(`render_thread.rs`, `deferred_renderer.rs`, `app.rs`, `standalone.rs`):
the mechanical change is commit 1, and everything that depends on the new
`Renderer` and `RenderThread` signatures has to land together in commit 2.

**Decisions**

- **D1 One renderer with an optional swapchain.** `Renderer::new_headless`
  makes an instance with no surface extension and a device with no
  `khr_swapchain`. A headless surface with a real swapchain was rejected: it
  still needs the extension the roadmap says headless must not need.
- **D2 The render thread renders offscreen.** With `RenderOutput::Offscreen` it
  draws into a `B8G8R8A8_SRGB` image. Rendering headless frames on the main
  thread was rejected: it would test a path players do not run.
- **D3 The threads run in step.** The render thread answers every packet
  with `FrameFinished` after waiting for the frame's fence, and the main
  thread waits for it. Counters and pixels travel in that event, so
  `FramePacket` is unchanged.
- **D4 One fixed step, set in one place.** `run_headless` advances
  `utils::clock` by `--dt` once per frame. `GameLoop` returns that step as
  the frame delta, which feeds the ECS `Time`; `CrustyGui` and the editor's
  timers (about 30 `Instant::now()` and `.elapsed()` sites) read the same
  clock. `--dt` is the frame interval; Rapier keeps its own fixed sub-step.
- **D5 Loading finishes inside the frame.** `WorldStreamer::synchronous`
  lifts the in-flight cap, waits for every result it asked for and ignores
  the budget. `ThumbnailCache::synchronous` does the same for thumbnails.
  Both keep their worker thread, so load order is request order.
- **D6 `--seed` goes through `utils::run_seed`.** It replaces OS entropy for
  entity and material ids and is folded into the script-graph and particle
  seeds. Without `--headless` nothing changes.
- **D7 Draw order by first use.** Materials are numbered in the order the
  frame's entity walk meets them, and the sort uses that number instead of
  an address. The windowed build's draw order within a batch key changes;
  what is drawn does not.
- **D8 `gpu_memory_bytes` counts logical bytes, UI included.**
  `GpuAllocator` wraps vulkano's allocator. `crusty-gui` renderers gained
  `with_allocator` constructors so the glyph atlas, UI vertex streams and
  blur targets are counted too. The skinning rings now round to 256 bytes
  instead of the device's alignment, which had made their size depend on
  the driver.
- **D9 `--validate` in both modes.** The messenger is never dropped, so
  errors from tearing the device down are counted, and `main` checks the
  count after everything is gone.
- **D10 One switch for user files.** `utils::user_files::ignore()` makes
  every user file load as its default and never be written. The headless
  editor therefore shows the built-in layout. It stays in Edit mode;
  pressing Play is M11.4's job.
- **D11 Output.** `frame_00060.png` (opaque RGBA8) and `counters.json`: the
  run's size, step, seed, device and driver, then one entry per captured
  frame with its image name and counters. `serde_json` writes it from
  `RenderCounters` itself, so a new counter appears without a change there.
- **D12 No audio device, and no audio.** The headless editor creates no
  `AudioEngine`, which is the engine's existing no-audio path. The roadmap
  says "a null backend"; Kira's mock backend would keep emitters ticking
  but has to be pumped by frame time. Left for the first replay that needs
  audio state. **The owner may want this done sooner.**
- **D13 Hot paths changed here.** M11 runs alone, and this task's scope
  names `game_client/` and the renderer, so they changed in this PR and not
  in separate ones.

**Acceptance**

| Item | Result |
|---|---|
| `cargo run -p game_client -- --headless --scene scenes/locomotion_demo.scene --frames 120 --capture out --capture-frames 0,60,119 --validate` exits 0 on Ubuntu with lavapipe, with three PNGs and a `counters.json` | ✅ Verified live. Exit 0, the four files, no validation message. About 3 s once built (Mesa 25.2.8, 16 cores). |
| The same command with `--features editor` captures the editor | ✅ Verified live. Exit 0; the frame shows the menu bar, Hierarchy, the scene in the viewport, Inspector and Console. |
| Two runs produce byte-identical PNGs and counters, for the locomotion demo and the streamed greybox world | ✅ Verified live at 1280x720 and proven by `game_client/tests/headless.rs` in both feature sets (two processes per scene, plus a third run that captures only the last frame and must match). |
| The windowed client and editor behave as before | ✅ Verified live under Xvfb on lavapipe, with `--validate`: the standalone client next to a build of `main` (same picture, both exit 0 after `--bench-secs`), and the editor (starts, draws its saved layout, no validation message). ❌ Not run on a real display or on Windows. |
| It builds on Windows | ✅ The Windows job passed on `54313d0` (run 46494322863), with Linux, wasm32 and Design lint. Running it there is M11.5. |
| A validation error makes the process exit non-zero (scope) | ✅ Proven by test: `a_validation_error_is_counted` creates an invalid buffer behind vulkano's checks and sees the count rise; `main` returns an error when the count is not 0. ❌ No live run has produced one, because the renderer has none. |
| `gpu_memory_bytes` (scope) | ✅ Proven by test (`counts_what_was_asked_for_and_forgets_it_when_freed`) and live: 77.8 MB on frame 0 of the demo at 1280x720, 88.8 MB from frame 1 (the UI's three full-size blur targets appear on first use), then constant for 600 frames. |

Full local gate (`scripts/ci_local.sh`) on Ubuntu: passed, 960 tests with
default features and 1,429 with `editor`, none skipped for lack of a device.

**Reviews.** A plan challenge by Claude Opus 5.5 before most of the code
existed found three blocking problems and eleven lesser ones
(`.scratch/m11-2/plan-challenge-opus.md`). Fixed: the editor's wall-clock
timers and asynchronous thumbnails (D4, D5); UI memory missing from the
counter and ring sizes that depended on the driver (D8); a render-thread
panic that could exit 0; `--validate` not changing the exit code with a
window, and teardown errors being lost (D9); a wrong `--scene` capturing a
fallback world; scattered `headless` checks around user files (D10); system
fonts and locale in UI text (headless uses the bundled fonts only); the
`counters.json` shape (D11); headless-only flags accepted without
`--headless`. Not done: a mock audio backend (D12) and a device selector
(ledger).

The AI reviewers on #19 then read the finished code three times.

- Round 1 (`54313d0`): Fable found nothing; Opus raised five design points
  and Codex one bug, a scene file that exists but fails to load still
  capturing the fallback world in the standalone build. All six were right.
  The repository's fixer fixed them in `1b71f6d`: one `RenderOutput` for the
  render thread and one `Output` for both apps in place of pairs of
  options, UI time on `utils::clock`, `counters.json` written with
  `serde_json` from `RenderCounters` (a new direct dependency of
  `game_client`; it was already in `Cargo.lock`), and the allocator adapter
  renamed and moved to `crusty-gui`'s `backend`.
- Round 2 (`1b71f6d`): Fable found a regression from this task: `--seed`
  was listed as headless-only, which broke `--benchmark --seed N`. Opus
  raised four design points. All five are fixed in commit 6: `--seed` is
  accepted without `--headless` again, with a test; the two copies of the
  end of a headless frame are one function; `FrameFinished` carries a
  `Result`; `GameLoop::fixed` is gone and the loop takes its step from the
  frame clock (D4); device selection takes the surface, and so only picks
  a device that has a queue able to present to it.

- Round 3 (`fc8849b`): four design points from Opus, fixed by the fixer in
  `f183f71`: `--scene` and `--validate` are read once for both apps; the
  standalone frame is one `standalone_frame` shared by the windowed loop
  and `--headless`, like the editor's; the material-order test calls the
  real numbering; `CountingAllocator` is simply `GpuAllocator`.

- Round 4 (`f183f71`): Fable found that the thumbnail worker thread was
  never joined. It holds clones of the device, so in the editor build the
  device could be destroyed after `--validate` had read its error count,
  or not at all. `ThumbnailCache` now joins it on drop (commit 8). Opus
  raised three more design points: the `utils::clock` module comment still
  described an editor-only clock (fixed in commit 8), and two that are left
  for the owner, in the deferred ledger.

Every fix commit was re-checked on Ubuntu: the quick gate, the headless
tests in both builds, the engine tests, and the acceptance captures, which
stayed byte-identical through all three rounds.

The Fable jobs show as failed. Each posted its review and then stopped at
the workflow's limit of 40 turns, which a diff this size exceeds.

**Deferred ledger**

- **Windows.** It builds there; running it is M11.5. The hosted runner has
  no Vulkan driver, so every device test skips on it.
- **Audio** (D12).
- **Device choice.** `select_physical_device` prefers a discrete GPU, so a
  machine with one renders headless frames on it. `counters.json` records
  the device and driver; M11.3 has to pin lavapipe
  (`VK_LOADER_DRIVERS_SELECT='*lvp*'` does it with no code) before it
  compares images.
- **Not covered by a capture yet.** Synchronous thumbnails, and the
  hash-ordered lists the survey found in the asset browser, selection sets
  and the pipeline registry, need a scenario that opens those panels
  (M11.4).
- **GPU particles.** The emit and simulate shaders take free slots with
  atomics, so slot order follows thread scheduling. Neither acceptance scene
  has an emitter.
- **UI arena count across drivers.** The UI vertex streams come from
  vulkano's arena allocator, which aligns to a device limit. The byte count
  could differ by one arena on another driver. M11.3 compares counters on
  Windows and will show it.
- **Real time that remains.** The profiler, the build dialog's elapsed
  label, the streamer's own timing figure for its overlay, and three
  timeouts that only fire on failure (render thread ready, 10 s; palette
  slot, 2 s; frame finished, 300 s).
- **The greybox world in the editor.** The editor's default camera sees
  almost none of it. Use the standalone build for the greybox golden, as
  M11.3 already says.
- **Other device tests still skip quietly.** `CRUSTY_REQUIRE_GPU_TESTS`
  guards `game_client/tests/headless.rs` only. The engine's own device tests
  skip without a driver and say so only on stderr.
- **Two design points from the fourth review pass are open**, both in
  `rendering/render_thread.rs` and neither a behaviour bug:
  `RenderThread::held_events` is a `RefCell` so that `wait_frame_finished`
  can take `&self`, where `&mut self` would be plainer; and the frame loop
  works out "is this frame offscreen" in three places that agree today but
  are not forced to. M11.4 changes this loop for replay captures and is the
  natural place for both.
- **`app.rs` grew** and is still one file.
- **`ROADMAP.md` ▸ Where we are** still says there is no frame capture. It
  is outside this task's row and section.
- **Packages on the agent machine.** `vulkan-validationlayers`, `xvfb`,
  `x11-apps`, `netpbm` and `libxkbcommon-x11-0` were installed for this
  task. CI gained only the first.

---

### M11.3 Golden images and counter checks
**Status:** ✅ **Complete** (2026-12-06),
[#22](https://github.com/nstoilov99/crusty-engine/pull/22). Verified live on
the agent machine and in the Linux CI job, from the same goldens. Running it
on Windows is not proven; M11.5 owns that.

**Goal:** a capture is compared with a committed reference, and a mismatch
produces something an agent can look at.

**What the roadmap said and what was true.** Checked against `d903718`:

- The tolerance logic in `crates/crusty-gui/tests/common/mod.rs` was private
  to that crate's tests and tied to its snapshot folder, as expected.
- The agent machine and the Linux CI job already had the same Mesa package
  (`mesa-vulkan-drivers 25.2.8-0ubuntu0.24.04.5`, from `noble-updates`).
  Nothing had to be installed or pinned to make them agree.
- "Reuse the tolerance" would have hidden real changes. Raising the ambient
  light by 2% moves no channel by more than 2, which is exactly what the
  `crusty-gui` tolerance allows. The acceptance check below fails only
  because the comparison is exact.
- `LP_NATIVE_VECTOR_WIDTH=256` is not enough to make two machines agree.
  The first CI run landed on an Intel Xeon and differed from goldens made
  on the agent machine's AMD Ryzen: 0.2% to 0.8% of the pixels, by one
  level (seven pixels of the editor by two). A run on an AMD EPYC matched
  byte for byte. The difference is between vendors, not between machines.

**Commit map**

| # | Commit | Package |
|---|---|---|
| 0 | `916de4a` | Claim |
| 1 | `9cb1aa1` | `crates/golden_image`: `compare`, `read_png`, `write_png`, 7 tests; the `crusty-gui` harness calls it |
| 2 | `3044cc2` | `tools/xtask` and the `cargo xtask` alias; `verify` and `--bless`; `tests/visual/infra.ron`; the goldens and `reference.json`; 16 tests |
| 3 | `e900431` | The Linux CI job and `scripts/ci_local.sh` run `cargo xtask verify`; CI uploads `target/visual/` when it fails |
| 4 | `5452e52` | Close-out docs |
| 5 | `4e9f0a7` | Review round 1, by the automatic fixer: frame names from the client's `counters.json`, `Image::new`, scenarios grouped by feature set, `reference.json` written last |
| 6 | `cc4b462` | `write_png` reports a failed final write |
| 7 | `525689b` | One `Tolerance` type behind an optional `serde` feature; `--bless` asked for by name |
| 8 | `e0e8de6` | The verification runs after the lints, in CI and in `ci_local.sh`; an empty upload is an error |

**Decisions**

- **D1 `tools/xtask` depends on no engine crate.** It builds the client and
  runs the binary, so `cargo xtask` itself compiles in seconds. Tests in
  `game_client/tests` were rejected: they cannot bless, have no command
  line, and would run once per feature set.
- **D2 The comparison is its own crate, `crates/golden_image`** (it depends
  on `png`, and on `serde` only when a scenario file reads a `Tolerance`). The `crusty-gui` harness calls it and keeps its own file
  policy and tolerance. A public module in `crusty-gui` was rejected: xtask
  would compile vulkano to compare two PNGs.
- **D3 Scenarios are RON, one file per track** (`tests/visual/infra.ron`),
  with goldens under `tests/visual/golden/<name>/`.
- **D4 Three scenarios:** `locomotion_demo` (standalone, 960x540, frames 0,
  60 and 119), `greybox` (standalone, 960x540, one frame: nothing moves in
  it) and `editor_default` (editor, 1280x720, one frame). 381 KB of PNG in
  git; Git LFS was rejected for that size.
- **D5 Images must match exactly unless a scenario sets a tolerance.**
  Every non-identical frame prints how many pixels differ and by how much,
  so a tolerance, if one is ever needed, is set from numbers.
- **D5a lavapipe is held to SSE4.1** (`GALLIUM_OVERRIDE_CPU_CAPS=sse4.1`,
  which Mesa reads in release builds). The same three scenarios were
  captured on GitHub runners at three levels. At the default level and
  without AVX-512, Intel and AMD differ. Without AVX and FMA, an Intel Xeon
  8573C, a Xeon 6975P-C, an AMD EPYC 7763 and the agent machine's Ryzen 7
  9700X write the same bytes. A tolerance was rejected: CPU noise and a 2%
  lighting change both move pixels by one level, so no per-pixel threshold
  separates them.
- **D6 One build per feature set, with the commands CI already runs**:
  `cargo build --workspace --bin game` and
  `cargo build -p game_client --features editor --bin game`.
  `-p game_client` alone resolves other dependency features than
  `--workspace` and would compile the engine again in CI. The two builds
  draw the same bytes (checked).
- **D7 The reference platform is checked, not installed.** On Linux `verify`
  pins the loader to lavapipe, and `tests/visual/golden/reference.json`
  records the device and driver strings. A run on another driver stops
  before anything is compared. Only a bless of every scenario may record a
  new driver, and it does so at the end, once every scenario succeeded.
  Installing an exact Mesa package in CI was rejected: Ubuntu's archive
  drops superseded versions, and the two machines already agree. **The
  owner may want this done differently**: see the ledger.
- **D8 Counters are compared exactly on every system.** The golden
  `counters.json` holds the per-frame counters only, so it carries nothing
  of the machine.
- **D9 Images are compared on Linux only.** Elsewhere `verify` checks the
  exit code and the counters. `--bless` is refused off Linux.
- **D10 Output goes to `<cargo target dir>/visual/<scenario>/`**: the
  captures, and for a frame that differs `.expected.png` and `.diff.png`
  beside it. The target directory comes from `cargo metadata`, so it is
  `target/visual/` in CI, which uploads it as the `visual` artifact when
  `verify` fails. The client binary is the one `cargo build` reports, not
  an assumed path.
- **D11 `--bless` is `verify` that copies what differs over the goldens.**
  The old golden and the difference image stay in the output folder, which
  is where a blessing PR takes its before and after images from.
- **D12 `scripts/ci_local.sh` runs it** in its full mode. `ci_local.ps1`
  does not yet: on Windows it needs a Vulkan device and is unproven until
  M11.5.
- **D13 `crates/crusty-gui` and the root manifest changed here.** The
  roadmap's scope names both, and M11 runs alone.

**Acceptance**

| Item | Result |
|---|---|
| `cargo xtask verify` passes on the agent machine and in the Linux CI job from the same goldens | **Verified live.** Agent machine (Ryzen 7 9700X): passes, and in the full local gate. GitHub runners: captures from an EPYC 7763 (run 47590392185), a Xeon 8573C and two Xeon 6975P-C (run 47591527798) are byte-identical to the goldens. The Linux job of `e0e8de6` (run 47595378995) ran on a Xeon 6975P-C, the model that failed before the pin, and found all five frames identical. |
| Changing one shader constant makes it fail with a difference image | **Verified live.** The ambient term in `lighting.frag` times 1.02: all three scenarios fail, with 9,109 to 17,368 pixels of a frame one level off (13,526 in the editor, up to two levels). The same numbers on the agent machine and on a CI runner. Reverted. |
| CI uploads the three images of a failing scenario | **Verified live.** Throwaway PR #23, run 47592774084: the Linux job failed at `cargo xtask verify` and its `visual` artifact holds the frame, `.expected.png` and `.diff.png` for each of the five frames. |
| It builds on Windows | **CI:** the Windows job builds, tests and lints `xtask` and `golden_image`. Running `verify` there is M11.5. |
| `--bless`, counter comparison, the driver check, scenario parsing | **Proven by tests**: 16 in `xtask`, 7 in `golden_image`. |
| The `crusty-gui` snapshot tests are unchanged | **Proven by tests**: all pass on the shared crate with no golden touched. |
| `verify` on Windows | **Not run** (M11.5). |

**Reviews.** A plan challenge by Claude Opus 5.5 before any code existed
(`.scratch/m11-3/plan-challenge-opus.md`) found three blocking problems.
Fixed: the default tolerance (D5), and a way to get the before and after
images of a bless (D11). Recorded for the owner, not changed: Mesa is not
installed at a fixed version (ledger). It also showed that `-p game_client`
would compile the engine twice in CI (D6), and predicted that CPUs could
differ where the driver strings do not, which the first CI run confirmed
(D5a).

The `code-review` skill then ran its two reviews of the code commits.
Fixed, and folded into the commits above: a bless of some scenarios on a
new driver recorded that driver for goldens it had not redone (D7); a frame
of the wrong size left no expected image; `verify` assumed the binary's
path, and now takes it from cargo (D10); a full run did not clear old
output, so CI could upload folders of removed scenarios; `cargo metadata`
failing was reported as a JSON error; a tolerance fraction of 1 or more was
accepted; `compare` did not check buffer lengths; the `crusty-gui` harness
lost the two sizes from its message; the path-in-front-of-an-error closure
was written ten times. Not changed: the cargo helpers stay in `verify.rs`
until a second command needs them.

The PR review (Claude Opus 5.5 and Codex) fixed: `verify` takes the frame
file names from the client's `counters.json` instead of rebuilding them;
scenarios are grouped by feature set in a map rather than by a sort and a
cache; `golden_image::Image` is built through `Image::new`, which checks
the buffer length, so `compare` no longer panics; `reference.json` is
written after the run and only when every scenario was blessed (D7); the
scenario file's comment no longer shows a tolerance value to copy. Claude
Fable 5.1 added: `write_png` returned `Ok` when the last write of the file
failed, because the encoder and the buffer were closed by being dropped
(fixed). It also noted that nothing runs `verify` on Windows; that is
M11.5, and KNOWLEDGE.md now says so. A second pass by Opus: `--bless` was
detected as "any flag", which a second flag would have turned into a bless
(it is asked for by name now); and xtask kept its own copy of `Tolerance`,
which is now the `golden_image` type behind an optional `serde` feature.
A third pass: the verification ran before the lints, so a Mesa update
would have hidden them (moved to the end of the job). Fable's last pass, on
`e0e8de6`, had no finding. Six design points from Opus were answered on
their threads and left for the owner; they are in the ledger.

**Deferred ledger**

- **Windows.** It builds there; running `verify` on Windows is M11.5, which
  also adds it to `ci_local.ps1`. `gpu_memory_bytes` is compared exactly and
  may be off by one UI arena on another driver (M11.2's ledger); M11.5 will
  show it.
- **Mesa updates.** CI and the agent machine take `mesa-vulkan-drivers` from
  Ubuntu's `noble-updates`. The day Ubuntu publishes a new revision, the
  required Linux check fails on every PR with the "this machine renders
  with …" message until the agent machine is upgraded and a re-bless PR
  merges. That is the roadmap's procedure. The alternative is to download
  the recorded `.deb` files from Launchpad in CI. **Owner's call.**
- **CPU differences.** Exact matching is proven on the four CPU models in
  D5a, not on every x86 CPU. `verify` prints the CPU model so that a runner
  that disagrees can be named; if one does, find what differs before giving
  a scenario a tolerance. Why AVX and FMA make the vendors differ was not
  found: Mesa's reciprocal and square-root approximations are compiled out,
  so the likely cause is where LLVM fuses a multiply and an add for each
  CPU model.
- **`GALLIUM_OVERRIDE_CPU_CAPS` is a Mesa debugging variable**, not a
  documented interface. A Mesa upgrade that drops it brings the vendor
  difference back; the re-bless PR for that upgrade must pass on an Intel
  and an AMD runner before it merges.
- **One target directory, one client binary.** `debug/game` is whichever
  feature set was built last. `verify` builds before each group, so another
  cargo build of the client in the same target directory during a run can
  swap the binary under it.
- **Stale goldens.** `--bless` removes golden frames a scenario no longer
  captures, but nothing removes the folder of a scenario that was deleted
  from its `.ron` file.
- **Scenarios with clicks, and the remaining panels** (M11.4).
- **Design points left open by the review** (Opus, none a bug):
  `FrameCounters` serves both the client's entry, which names an image, and
  the golden's, which does not; the tolerance range check is in xtask and
  not beside the type; `features` is a free list where a closed
  `build: Editor` field would catch typos and reordered lists (the roadmap
  says "build features"); `check_reference` returns a bare bool;
  `CMAKE_POLICY_VERSION_MINIMUM` is now set in `ci.yml`, `ai-fix.yml`,
  `ci_local.sh` and xtask, where one `[env]` entry in `.cargo/config.toml`
  would do (a repository-wide build change: M12); and the CI upload names
  `target/visual` itself instead of taking the path from `verify`.
- **`ROADMAP.md` ▸ Where we are** still says there is no frame capture. It
  is outside this task's row and section.

### M11.4 Input replay and UI automation
**Status:** ✅ **Complete** (2026-12-07), in two PRs:
[#24](https://github.com/nstoilov99/crusty-engine/pull/24) (the mechanism,
the default layout and two scenarios) and
[#25](https://github.com/nstoilov99/crusty-engine/pull/25) (every other
surface and three scenarios). Verified live on the agent machine and in the
Linux CI job. Running it on Windows is not proven; M11.5 owns that.

**Goal:** an agent drives the game and the editor from a script, and finds
widgets by name instead of by pixel position.

**What the roadmap said and what was true.** Checked against `79aa1c2`
(part 1) and `8229ad0` (part 2):

- **"Events are injected where `winit` events arrive."** A keyboard
  `WindowEvent` cannot be built outside winit 0.30: `KeyEvent` and
  `Modifiers` have private fields. Both apps now take an engine-owned
  `HostInput`, which a window event is converted to and a replay builds.
- **"The undo step uses a hierarchy delete."** A hierarchy delete could not
  be undone: the Delete key and the context menu despawned with no command.
  It goes through the undoable delete now (D6).
- **"`crusty-gui` gives every widget a stable id path."** A widget's `Id` is
  a hash seeded per process, so a path is a second thing: a string of names.
- **The roadmap's example path `dock/inspector/transform/position.x`** is
  `dock/inspector/Transform/Position/x`: names are the labels on screen.
- **"The graph editor opened on `runner_demo.graph`"** opens at 18% zoom,
  where nodes are 5 px bars with no pins. The scenario frames a node first.
- **"Moving a panel in the dock layout"** by replay needed the dock's drop
  buttons in the UI tree; they were painted, not widgets, and a tab let go
  anywhere else was silently lost in a headless run.
- **"Ids for every existing editor panel."** Part 1 checked the Inspector
  with the Player selected and took that for the Inspector. Part 2 found
  more component sections with unnamed widgets (the Mesh Renderer's asset
  fields, the light's direction) and now adds every component type in a
  test.

**Commit map**

| PR | Commit | Package |
|---|---|---|
| #24 | `2878b22` | `crusty-gui`: `ui_tree`, `named`, `name_next`, `record`; every built-in widget and the dock record themselves |
| #24 | `096632a` | `HostInput`; `handle_input` in both apps |
| #24 | `372878a` | The replay file and player, `--replay`, `--dump-ui`, named captures, asserts, `Context::widget_point` |
| #24 | `742cc53` | Names for the default layout and the Inspector; `named_field`; the undoable hierarchy delete; the headless guards |
| #24 | `1208785` | `xtask`: the `replay` field and the `content/` check; `editor_session` and `locomotion_walk` |
| #24 | `1367bdc` to `21e34dc` | Failure messages, docs, the code review and five rounds of PR review |
| #25 | `06f0a79` | The `AssertNamed` step |
| #25 | `4d100c6` | The Assets tab |
| #25 | `32329ce` | The graph editor and the animation canvases; `node` and `pin` kinds; `Ui::named_in`; a combo box takes its field's name |
| #25 | `ea8b603` | `graph_editor` and `anim_pipeline`; the Assets grid ordered by path |
| #25 | `22fcb53` | Dock drop targets; the carried panel's scope; a headless float is an error; `dock_move`; `verify` watches the root settings files |
| #25 | `2b5ad0a` | The curve, blend space, mesh, input action and mapping context editors, and Input Settings |
| #25 | `645c103` | The settings windows, the dialogs, the popups, the Inspector's sections; the `DropFiles` step |
| #25 | `24d1a04`, `1dfd1f6` | The graph canvas's find bar and rename field; close-out docs |
| #25 | later commits | The code review's fixes and the PR review rounds, listed in the PR description |

**Decisions**

- **D1 One engine-owned input event, `HostInput`,** holding winit's plain
  value types. Each app has `handle_input(&HostInput)`: UI, then hotkeys,
  then `InputManager`. Rejected: a synthetic `WindowEvent`, which cannot
  carry a key.
- **D2 A widget path is a string of names,** separate from `Id`: the scopes
  a widget is drawn in, then its label or a given name. Every name is one
  segment (`/` becomes `|`), so a name that comes from data needs no
  escaping.
- **D3 The tree is a flat list recorded during the frame.** Recording is
  off unless a replay or `--dump-ui` asks. `Ui::interact` adds a region,
  which a later `Ui::record` with the same `Id` completes.
- **D4 A replay is RON, steps tied to frame numbers.** Input of frame N is
  delivered before frame N and resolves widgets in the tree of frame N-1. A
  press and its release are on different frames.
- **D5 `--replay` and `--dump-ui` need `--headless`.** With a window,
  frames are not on a fixed step.
- **D6 The hierarchy's Delete is undoable,** which changes two things: it
  deletes every selected entity, and while a graph, curve or blend-space
  tab is active it no longer deletes the selected entity as well.
- **D7 A scripted run must leave the project alone.** `verify` fails a
  replay scenario after which `content/` or a `.ron` file beside it
  changed. A headless editor refuses to start a build.
- **D8 `AssertNamed` checks the tree where a replay stands,** and the panel
  tests are replays that walk from surface to surface. Rejected: one
  `--dump-ui` run per surface, which cannot check a menu or a dialog opened
  on the way.
- **D9 Lists name their rows by what they show:** an entity by its name, an
  asset or a folder by its path under `content/`, a graph node by its
  title (`#2` for a repeat, in node-id order), a transition by the states
  it joins, a plugin and a shortcut by their ids. A hierarchy row, an
  asset or a graph node that is scrolled away stays in the tree with an
  empty rectangle (in part 1 such a row was left out of the tree).
- **D10 A graph node is clicked on its header,** and a node whose header is
  under another node is out of view. The centre of the body is often a pin
  or a value field.
- **D11 Drop targets are widgets while a tab is carried,** for every leaf.
  A target is only the part of its button below the tab bar, where a
  release does what the name says. A replay moves a tab in single steps.
  Rejected: `Drag { from, to }`, whose target is looked up before the tab
  is picked up.
- **D12 A headless run that would open a float window fails** on that
  frame, through `Host::script_error`.
- **D13 The layout profile does not switch while a tab is carried.** Before,
  carrying a document tab could swap the dock tree it was about to be
  dropped into.
- **D14 A combo box's id source is its name only for want of another.** In
  a field or after `name_next` it stays out of the tree. Two paths from
  part 1 changed: `dock/inspector/Rigid Body/Type/rb_type` is
  `…/Rigid Body/Type`, and `dock/inspector/add_component` is
  `…/add component`.
- **D15 `DropFiles` opens the Import dialog.** A dropped model file copies
  nothing until Import is clicked.
- **D16 The task was delivered in two PRs,** on the advice of the first
  plan challenge. The second challenge advised a third; that was declined:
  the remaining packages were the same kind of change under the same test.

**Acceptance**

| Roadmap item | Result |
|---|---|
| The four replay scenarios pass in `cargo xtask verify` on Ubuntu | Verified live and in CI: `editor_session`, `locomotion_walk`, `graph_editor`, `anim_pipeline`; `dock_move` is a fifth |
| `--dump-ui` lists every interactive widget of the default editor layout with a unique id | Proven by tests in `game_client/tests/replay.rs`: the layout, each menu, the Profiler tab, the Inspector's sections (all but the Animation Player) |
| Moving a panel in the dock layout does not break a replay that clicks by id | Verified live: `dock_move` carries the Hierarchy under the Inspector, then selects entities and reads the Inspector by the same paths |
| Ids for every existing editor panel (scope) | Proven by tests for the list in the PR; **not run** for the surfaces in the ledger |
| Anything on Windows | **Not run** (M11.5) |

**Review notes.** Each PR had a read-only plan challenge by Claude Opus
before its packages, the `code-review` skill before it was marked ready,
and the repository's PR reviewers after; every finding and what was done
with it is in the two PR descriptions. What the reviews changed most:

- Part 1: the task was split in two; a key pressed and released in one
  frame is refused; duplicates fail the dump tests, not every run.
- Part 2: a node is clicked on its header; drop targets are cut to where a
  release docks, and are gone on the release frame; the carried panel has
  a scope of its own; the layout no longer switches under a carried
  document tab (a test fails without that); `DropFiles` replaced a plan
  to leave the Import dialog unchecked.
- Part 2's code review found that several checks passed on things that
  had not opened (a menu that does not exist, a settings page that did not
  change, sections a filter hid). Each `AssertNamed` is now followed by an
  assert on a widget of the thing it checks.

**Deferred ledger**

- **Windows.** Nothing here ran on Windows beyond the build and the unit
  tests. M11.5.
- **Named but opened by no test:** a plugin's panel, the Inspector's
  Animation Player and the Particle Effect's Rendering group, and several
  parts of the graph editor. The list is in `docs/KNOWLEDGE.md` ▸ Replay
  Gotchas ▸ "What no test opens".
- **Shift with a letter never fires a shortcut** in the editor: the key
  arrives as the capital and the keymap binds the lower case. The graph's
  Shift+C and its align keys are dead. Found when a replay's Shift+C did
  nothing; not fixed here.
- **The part 1 follow-up "no scenario opens those panels yet"** is half
  closed: the Assets grid and its thumbnails are in two scenarios now, but
  with one tile. A hash-ordered list in a panel no scenario captures would
  still go unnoticed.
- **The carried tab's panel is live under the pointer:** the release that
  docks it can also click one of its widgets.
- **Small leaves.** In a leaf under 186 px tall the `north` drop target
  is cut short, and at 110 px it is gone; a replay that needs it has to
  make the leaf taller first.
- **Synthesized node titles** (`Get Speed`, `Timeline: duck_hop`) change
  with the node's settings, and so does the node's path.
- **The Inspector's Add Component does not mark the scene unsaved.** Seen
  in a replay; it belongs with "Inspector edits bypass undo" (M18.2).
- **Ctrl+D in the editor makes two copies,** and no Duplicate has an undo
  entry (found in part 1; M18.2).
- **No raw mouse-look step, and `ViewportClick` has nothing to select**
  until the editor viewport has click-to-select (M18).
- **Design points left open by the reviews of part 1** (Opus, none a bug):
  `record_scope`/`end_scope` as a pair where a closure form would pair
  itself, and the US keyboard table living in `game_client/src/replay.rs`.

### M11.5 Windowed smoke test and the agent entry point
**Status:** ✅ **Complete** (2026-12-07), in two PRs:
[#26](https://github.com/nstoilov99/crusty-engine/pull/26) (the `--smoke`
flag, `cargo xtask smoke`, the Linux job and the agent entry point) and
[#27](https://github.com/nstoilov99/crusty-engine/pull/27) (everything on
Windows). Verified live on the agent machine and in both CI jobs, on Mesa's
lavapipe. Not run on a real GPU; M11.6 owns that.

**Goal:** the real window and swapchain path is exercised on both systems,
and agents have one documented way to check their work.

**What the roadmap said and what was true.** Checked against `15c7051`
(part 1) and `0c97e47` (part 2):

- **"The windowed client and editor run 120 frames … and exit 0."** A
  windowed run never ended by itself and never failed: a frame that could
  not render printed and went on, and a failed start exited 0. The verdict
  had to be built (`Smoke`), and the render thread had to report its
  failures (`RenderHealth`): 16 of its failure paths ended in a
  `log::error!` that no logger printed.
- **"Resize once."** The first plan checked that the window reports the
  new size. That passes with a stale swapchain. The verdict needs a
  swapchain of the new size and frames presented to it, and on Windows that
  is what failed.
- **"Try Mesa's lavapipe build for Windows; if that does not work within a
  day …"** It worked on the second probe run, within an hour. The hosted job
  runs `verify` and `smoke`; nothing is deferred to M11.6 except a real GPU.
- **"Windows runtime proof for everything in M11.2–M11.4."** Two things
  were broken on Windows and no test had seen them, because every device
  test skipped there: the swapchain did not follow a resize on a driver
  that does not report it, and one editor widget was named with a
  backslash.

**Commit map**

| PR | Commit | Package |
|---|---|---|
| #26 | `4ae2fc2` | The `--smoke` flag and its verdict; `RenderHealth` and `fault!`; a failed windowed start exits 1; `shutdown` drops the response channel before the join |
| #26 | `d90f709` | `cargo xtask smoke` |
| #26 | `a97dc20` | The smoke step in the Linux job and in `scripts/ci_local.sh` |
| #26 | `7d7f161` | Docs: `CLAUDE.md` ▸ Before Making Changes, the `run-app` skill |
| #26 | `b51e1af` to `27f26c4` | Three rounds of PR review |
| #27 | `8c23dc3` | The render thread remakes a swapchain whose window has another size (`outgrown`, `window_extent`) |
| #27 | `61ac597` | `crusty-gui`: a widget's name has `\|` for `\` as for `/` |
| #27 | `3c61c6a` | `tools/xtask/src/project.rs`: what `verify` and `smoke` share |
| #27 | `627f432` | `verify` names the device on every system and fails a capture nothing was drawn in; a Windows test of stopping a hung run |
| #27 | `bab0558` | `scripts/ci_install_vulkan.ps1`; the Windows job requires the device tests and runs `verify` and `smoke`; `permissions: contents: read` |
| #27 | `28987ae` | `scripts/ci_local.ps1` ends with `verify` and `smoke` |
| #27 | later commits | The code review's points and the PR review, listed in the PR description |

**Decisions**

- **D1 A client flag, `--smoke`, makes a windowed run end itself:** 120
  frames, a request for a size 160x90 smaller after frame 60, then the
  event loop ends and the exit code is the verdict. Rejected: resizing from
  outside with `xdotool`, which has no Windows counterpart and cannot tell
  whether the swapchain followed.
- **D2 The verdict is taken from the render thread, after it has stopped.**
  It passes when the app started, 120 frames ran, the render thread
  reported no failure up to its end, the window took the other size, a
  swapchain of that size was made after the request, and frames were
  presented to it.
- **D3 `--smoke` leaves the machine alone:** no user file is read or
  written, no server is contacted, the mouse is not captured. It refuses
  `--headless`, `--replay`, `--connect`, `--benchmark` and `--bench-secs`.
- **D4 `cargo xtask smoke` runs both builds** with `--smoke --validate`,
  each in a process group of its own, for at most 180 s, and fails a run
  that changed a project file. Linux: `xvfb-run` and lavapipe. Windows: the
  desktop and the machine's driver.
- **D5 A failed windowed start exits 1 for every run,** not only under
  `--smoke`. It used to exit 0.
- **D6 The task was split.** The Windows half had its own risks (a device
  on a runner with no GPU, tests that had never run there) and the Linux
  half was useful without it.
- **D7 The Windows device comes from a script of ours, not an action.**
  `scripts/ci_install_vulkan.ps1` downloads the LunarG SDK 1.4.363.1 and
  lavapipe from `pal1000/mesa-dist-win` 25.2.8 (the Linux reference's Mesa
  version), checks both by SHA-256 and registers the driver in the
  registry. Rejected: `jakoch/install-vulkan-sdk-action`, which the first
  probe used: pinning its commit does not pin the driver it downloads.
  Rejected: `VK_DRIVER_FILES`, which the loader ignores in an elevated
  process.
- **D8 The install step proves the device** (lavapipe alone, the validation
  layer, the loader in `System32`), because most device tests skip quietly
  without one.
- **D9 The swapchain follows the window, not the driver.** Part 1 left the
  engine alone, since X11 reports every resize. Windows does not, so the
  render thread now compares the sizes. It asks the window only when a
  packet's size differs from the swapchain's: the packet alone is a frame
  or two old, and remaking for it would drop every frame of a drag.
- **D10 Counters stay exact on every system, and no golden is forked per
  system.** All eight scenarios' counters on lavapipe for Windows equal
  Linux's. Where images are not compared, `verify` now also fails a capture
  of the wrong size or of one colour.
- **D11 The Windows job mirrors the Linux job** rather than getting a job of
  its own for the harness, which would build the client twice.
  `ci.yml` gets `permissions: contents: read`.

**Acceptance**

| Item | Result |
|---|---|
| `cargo xtask smoke` passes on Ubuntu under Xvfb | **Verified live:** agent machine and the Linux job, 0 of 2 runs failed |
| `cargo xtask verify` and `cargo xtask smoke` pass on Windows | **Verified live** on the hosted job with lavapipe: `verify` 0 of 8 scenarios failed (twice) and `smoke` 0 of 2 runs failed (three times) in [run 47932154647](https://github.com/nstoilov99/crusty-engine/actions/runs/47932154647), and in the `Windows` job from #27 on. **Not run** on a real GPU |
| A fresh agent following `CLAUDE.md` alone can run the harness | **Verified live** in part 1: a sub-agent given only `CLAUDE.md` ran `verify`, `smoke` and the full gate with no help |
| (part 2) The GPU tests of M11.2 to M11.4 are required on Windows | **Verified live:** 2,623 tests pass on the runner with `CRUSTY_REQUIRE_GPU_TESTS` set, which fails `game_client`'s tests without a device. For the other device tests the install step checks the device; its failing direction is **not run** |
| (part 2) `scripts/ci_local.ps1` runs `verify` and `smoke` | **Verified live** on the hosted runner, where the whole script ran and passed in the same run (2,623 tests, `verify`, `smoke`). **Not run** on a developer's machine |

**Review notes**

- **Plan challenges (Claude Opus, read-only, before any code).** Part 1:
  the smoke could pass with no new swapchain, the render thread's failures
  were invisible, exit could deadlock on a full channel, and the task
  should be split. Part 2: `verify` on Windows could pass with nothing
  drawn and did not say which device ran; only `game_client`'s tests are
  guarded by `CRUSTY_REQUIRE_GPU_TESTS`; a job timeout would cancel the
  uploads; never export `VULKAN_SDK`. All taken.
- **Part 1's code review** found that stopping a hung run killed nothing
  (Ubuntu's `kill` reads a negative id as an option), that a render fault
  in the last queued frames passed, and that `--bench-secs=5` was not
  refused. Fixed, with tests.
- **PR review of part 1:** Codex and Fable each found that the verdict was
  taken before the queued frames finished; fixed by stopping the render
  thread first. Fable had no finding on the last two commits.
- **Part 2's code review** (two read-only sub-agents, one against the
  repo's standards and one against the roadmap) found no bug in the code.
  It found claims in the docs and the description that said more than the
  logs did (how often `verify` ran, what the download cache guarantees,
  that no test skipped), which were corrected, and that
  `recreate_swapchain` read the window's size a second way with two
  `unwrap()`s; it now uses `window_extent`.
- **PR review of part 2** is recorded in #27's description.

**Deferred ledger**

- **A real GPU.** `verify` and `smoke` have run on lavapipe only, on both
  systems. `scripts/ci_local.ps1` now runs them on the developer's GPU and
  nobody has done that yet. `verify` compares counters exactly there;
  `gpu_memory_bytes` may be off by one UI arena on another driver (M11.2's
  ledger). M11.6's runner is the first place that will show it.
- **`verify` has no time limit per scenario.** `smoke` has one. In CI the
  step's limit covers it.
- **Device tests outside `game_client` still skip quietly** without a
  device (M11.2's ledger, unchanged). On the Windows job the install step
  guarantees the device.
- **The SDK and Mesa versions on Windows are fixed.** Raising either is a
  PR of its own: a newer validation layer may report new errors.
- **`windows-latest` is a moving label** (today Windows Server 2025 with
  Visual Studio 2026); the Linux job is pinned to `ubuntu-24.04`.
- **The resize has 60 frames to arrive.** It was enough on every run on
  both systems, all on lavapipe. If a window manager ever answers later, the fix is a wait
  in time, not in frames.
- **Design points left open by the reviews of part 1** (Opus, none a bug):
  the two `GameApp`s each carry the same two fields and three-line methods
  for the smoke; and `smoke::outcome` also returns a failed start.

---

### M11.6 GPU runner workflow and baselines
**Status:** ✅ **Complete** (2026-12-25), in two PRs:
[#29](https://github.com/nstoilov99/crusty-engine/pull/29) (GPU timers,
presets, camera paths and `cargo xtask bench`) and
[#30](https://github.com/nstoilov99/crusty-engine/pull/30) (the workflows,
the committed baseline and the owner's setup page). The bench is verified
live on the owner's RTX 5080. **The workflow has never run on a GitHub
runner:** none is registered, which is the owner's decision
(`docs/gpu-runner-setup.md`).

**Goal:** frame timings are measured on real hardware without the owner
doing anything by hand.

**What the roadmap said and what was true:**

- **"A deliberate 10% slowdown … fails the job"** needs a bench that passes
  against itself first. The first rule (the faster half of 15 runs) failed
  16 of 42 comparisons of one build, all on the composite pass, which takes
  8.8 or 10.9 microseconds a frame, the same in every frame of a client run.
  With the fastest 2 of 15, none of those 42 failed.
- **"Without the owner doing anything by hand."** The repository is public,
  and GitHub advises against self-hosted runners there. The setup page says
  so first, and recommends measuring by hand. Until the owner decides, an agent
  with access to the desktop runs the bench by hand, when the owner is not
  using the GPU.

**Commit map**

| PR | Commit | Package |
|---|---|---|
| #29 | `2d39e56` | GPU timestamps around every pass of a headless frame |
| #29 | `166fc9b` | `--timings`, `--preset`, `--camera-path`; `presets/floor.ron` |
| #29 | `cc15d33`, `31b3805`, `84b1178` | `cargo xtask bench` and how its runs combine |
| #29 | `1dfeae5` to `275d170` | The reviews' points |
| #30 | `ci: measure main and labelled PRs on the GPU runner` | `gpu.yml`, `gpu-label.yml`, `docs/gpu-runner-setup.md` |
| #30 | `perf: commit the RTX 5080 baseline` | `benchmarks/baseline-5080.json`, measured at `84b1178` |

**Decisions**

- **D1 The bench drives the headless client:** the same frames every run,
  no window, no present. Rejected: `--benchmark`, which bypasses the render
  thread.
- **D2 One chain of timestamps, not a pair per pass,** so the passes add up
  to the frame.
- **D3 Runs combine frame by frame:** the time of frame N is the mean of
  its fastest 2 of 15 times, then p50 and p99 over the frames. The limits
  are the roadmap's, +5% and +10%, with no exception for short passes.
  *Changed on 2026-12-29:* a difference under 0.005 ms is ignored
  ([M15.6](#m156-fog-and-the-whole-gate)).
- **D4 A baseline names its machine and its scenes.** `--check` fails when
  either differs; only an RTX 5080 can `--bless`.
- **D5 A busy GPU is refused** by `--check` and `--bless`.
- **D6 The job also runs `verify` and `smoke`,** and measures even when one
  of them failed.
- **D7 The runner is started by hand and not as a service.** A service has
  no desktop, and the owner plays on that PC.
- **D8 The task was split**, because the bench is useful without a runner.

**Acceptance**

| Item | Result |
|---|---|
| With the runner registered, a merge to `main` produces a timing report | **Not run:** no runner is registered. The command it runs is verified live on that PC by hand |
| A deliberate 10% slowdown on a PR with the label fails the job | **Not run** as a job. **Verified live** by hand: `bench --check` exits 1 for a slower lighting pass and for slower recording, and names only those |
| While `GPU_RUNNER` is unset, no GPU job is queued | **Verified live:** on #30, with the `gpu-check` label, the job was skipped at once ([run](https://github.com/nstoilov99/crusty-engine/actions/runs/51715662818)) |
| `verify` and `smoke` pass on this runner | **Verified live** by hand on the RTX 5080, last on the branch of #30. **Not run** as a job |

**Review notes** are in the descriptions of #29 and #30: a plan challenge
(Claude Opus), a code review and an independent review (GPT Sol) for part 1,
an independent review for part 2.

**Deferred ledger**

- **The first run on a GitHub runner,** once the owner registers one: a
  merge to `main`, then a labelled PR with a slowdown.
- **The label stays on a PR with a merge conflict.** #30 used
  `pull_request_target` to avoid that. It never started, because GitHub
  blocks that event by default in public repositories since 2026-12-02; #31
  went back to `pull_request`.
- **A git tool that refreshes the index makes `game_client` rebuild** before
  a bench, because its build script stamps the commit. It costs minutes and
  changes no result.
- **The bench does not see random stalls,** nor contention between the main
  and the render thread (`docs/KNOWLEDGE.md` ▸ Benchmark Gotchas).
- **The timings are of a headless frame,** so of no swapchain and no
  present.

---

---

## M12: Build diet, upgrades and shared-API changes

### M12.1 Remove unused dependencies and put networking behind a feature
**Status:** ✅ **Complete** (2026-12-25), in
[#31](https://github.com/nstoilov99/crusty-engine/pull/31).

**Goal:** the build carries nothing it does not use.

| | Before | After |
|---|---|---|
| Packages in `Cargo.lock` | 710 | 700 |
| Packages in the default client (`cargo tree -e normal`, every system) | 562 | 558 |
| In the editor | 609 | 599 |
| In the client without `net` | not possible | 377 |

**What the roadmap said and what was true:**

- **"Unused parts of `rendering/2d`."** All of it was unused, and so were the
  2D scene types and `Camera2D` that only it needed. Two `mod.rs` files next
  to it were never compiled, so no compiler could report them. With the
  forward pipelines, that commit deletes about 2,300 lines.
- **Not in the roadmap: exports.** They build with `--no-default-features`
  and a list of features, so a new default feature is silently missing from
  every exported game until it is in that list.

**Decisions**

- **D1 `net` is a default feature, and `editor` includes it.** Play As Client
  needs it.
- **D2 Without `net`, `NetSession` is an empty enum** (`net_offline.rs`), so
  the client's code around `Option<NetSession>` is the same in both builds.
  Rejected: a `cfg` at every use.
- **D3 An offline client that is told to connect says that it cannot** and
  plays offline, for `--connect` and for `auto_connect` in `net_config.ron`.
- **D4 Every export keeps `net`** (`EXPORT_BASE_FEATURES`), as before. This is
  not the end state: a `multiplayer` plugin whose manifest names the feature,
  as `graph_scripting`'s does, would let a project leave it out.
- **D5 CI lints the offline client and checks its dependencies** on Linux,
  for the dependencies of Linux and Windows (`scripts/lint_offline_deps.sh`;
  every system until 2026-12-27, when `js-sys` began to name `tokio` for
  Emscripten). A new target has to be added there.
  Its feature set has one name, `base` (renamed in M12.2), which is also part
  of `default`.
- **D6 `hud` includes `net`.** All the HUD shows comes from the server, so a
  HUD without networking was built and never drew.

**Acceptance**

| Item | Result |
|---|---|
| `cargo tree` for the offline build has no `spacetimedb-sdk` and no `tokio` | **Verified live**, and checked by CI. The check fails when a dependency that is there is put on its list |
| The PR states the lock-file package count before and after | 710 and 700. The roadmap's 708 was the count of 2026-11-30, before M11.3 added two |
| `cargo xtask verify` and all CI jobs pass, including an offline-build check | **Verified live**, locally and in #31 |
| An offline client runs | **Verified live** in a window on lavapipe: `--smoke` passes, and `--connect` prints that the build has no networking |

**Deferred ledger**

- **A single-player export without networking** (D4), when someone wants the
  smaller file.
- **An export with `net` was not run on Windows.** Tests hold the feature
  list; nothing was exported.

### M12.2 Dev profile that does not fill the disk
**Status:** ✅ **Complete** (2026-12-25), in
[#32](https://github.com/nstoilov99/crusty-engine/pull/32).

**Goal:** a debug build that stays debuggable in the workspace's own code and
costs far less disk.

Clean debug builds on Ubuntu, `du -sm` of an empty target directory:

| | Before | After | |
|---|---|---|---|
| `cargo build --workspace` | 9,015 MB | 3,219 MB | 64% smaller |
| and then `-p game_client --features editor` | 13,564 MB | 4,680 MB | 65% smaller |

**What the roadmap said and what was true:** incremental sessions are not
what fills `target/`. When the build machine's held 168 GB, 1,166 of its
1,168 incremental directories had one session. What adds up is artifacts of
configurations no longer built; see `docs/KNOWLEDGE.md` ▸ Build Directory
Gotchas.

**Decisions**

- **D1 `line-tables-only` for the workspace, no debug info for the rest**
  (`[profile.dev]` in the root `Cargo.toml`). The two patched crates in
  `crates/` are not workspace members, so they count as the rest.
- **D2 A debugger no longer shows variables.** Whoever needs them in the
  workspace's code sets
  `CARGO_PROFILE_DEV_DEBUG=full` for that build. It leaves a second copy of
  the workspace's crates. Rejected: a second profile, which would compile
  every dependency again too.
- **D3 The optimisation levels are unchanged.** They were not measured.
- **D4 M12.1's feature `base` is now `no-net-defaults`**: the export code calls
  other features its base.

**Acceptance**

| Item | Result |
|---|---|
| A clean debug build of both feature sets is at least 40% smaller | **Verified live**: 65% |
| A panic in workspace code still prints file and line | **Verified live**: a panic put into `pack_directory` printed `engine/src/engine/assets/pak.rs:39:43`, and the backtrace had the line of its caller in `pak_tool` |

**Review notes.** One independent review (GPT Sol) of the plan and the diff:
nothing wrong with the profile, four corrections to these docs, all taken.

**Deferred ledger**

- **The saving on Windows was not measured.** Debug info is in separate PDB
  files there.

### M12.3 One math library
**Status:** ✅ **Complete** (2026-12-25), in
[#33](https://github.com/nstoilov99/crusty-engine/pull/33).

**Goal:** `glam` only. `nalgebra-glm` pulled a second `nalgebra` and `simba`.

About 650 uses in 40 files moved to `glam`. `Cargo.lock` went from 700 to 697
packages.

**What the roadmap did not say:** the two libraries do not give the same
numbers. On random inputs, quaternion to matrix differs in 96% of cases,
rotating a vector in 97%, a quaternion product in 76% and normalizing a vector
in 54%, mostly in the last bit. The golden images have no tolerance, so a
plain translation would have needed a re-bless.

**Decisions**

- **D1 `math::exact_rot` holds the formulas for a `Transform`'s rotation**, which give
  what nalgebra gave, bit for bit. Rejected: glam's operators and new goldens,
  which changes math and needs the owner; a module with the old function
  names, which would keep them alive.
- **D2 Quaternions are still not normalized on load.** In a `Transform`, one
  of another length scales the matrix by its square, as before.
- **D3 Rapier keeps its own `nalgebra`**, behind `physics_adapter`.
- **D4 The Inspector's rotation fields keep a bug** found on the way (see the
  ledger): fixing it is not a change of library.

**Acceptance**

| Item | Result |
|---|---|
| `nalgebra-glm` is gone from `Cargo.lock`, and `nalgebra` appears once | **Verified live**; `simba` too |
| Every golden image is unchanged, with no re-bless | **Verified live**: 8 of 8 scenarios, every counter too |
| All tests pass, including the WASM parity suite | **Proven by tests**; the WASM parity test **verified live** against a local SpacetimeDB 2.16.3 (CI does not run it). It covers `game_shared`, which used `glam` before |
| Old and new give the same bits | **Proven by tests** on 200,000 random inputs for every function that reaches a picture, a file or a saved number (in the first commit, while both were there); checksums of the old results stay as a test. One known difference: the determinant, of which the cooker uses the sign, is rounded differently, so the winding of a mesh scaled to nearly nothing (1e-8 on one axis) can change |
| Cooked collision is the same | **Verified live**: `main`, `locomotion_demo` and `greybox` cooked with the old and the new build, 91 files byte-identical |
| The editor shows the same | **Verified live**: `--dump-ui` of the five editor scenarios is byte-identical |

**Review notes.** A plan challenge (Claude Opus) before any code found that a
plain translation would change the goldens, and gave the formulas. An
independent review of the diff (GPT Sol) had four findings: a test input, two
statements in the docs and the missing parity run are fixed; the determinant's
rounding is kept and recorded above.

**Deferred ledger**

- **The Inspector's rotation fields:** it shows the angles about Z, Y and X in
  the fields X, Y and Z, and reads the fields as X, Y and Z. Editing one field
  of an entity turned about X or Z changes its whole rotation. **Fixed**
  2026-12-25, before M18.2.

### M12.4 Vulkan device features
**Status:** ✅ **Complete** (2026-12-25), in
[#34](https://github.com/nstoilov99/crusty-engine/pull/34).

**Goal:** the device is created with the features the next milestones need,
and the engine knows what the hardware offers.

The engine needs Vulkan 1.2 and ten device features, listed in
`core::device_caps::REQUIRED`. The floor card has all of them, so nothing went
to the owner.

| | lavapipe, Mesa 25.2.8 (Ubuntu) | GTX 1060 6 GB, driver 495.44 |
|---|---|---|
| Vulkan | 1.4.318 | 1.2.186 |
| `multiDrawIndirect`, `drawIndirectCount`, `drawIndirectFirstInstance`, `shaderDrawParameters` | yes | yes |
| `runtimeDescriptorArray`, `shaderSampledImageArrayDynamicIndexing`, `shaderSampledImageArrayNonUniformIndexing` | yes | yes |
| `descriptorBindingPartiallyBound`, `descriptorBindingSampledImageUpdateAfterBind`, `descriptorBindingVariableDescriptorCount` | yes | yes |
| Textures in update-after-bind sets, at most | 1,000,000 | 1,048,576 |
| `maxDrawIndirectCount` | 4,294,967,295 | 4,294,967,295 |
| `maxStorageBufferRange` (one descriptor) | 134,217,728 bytes | 4,294,967,295 bytes |
| `maxSamplerAllocationCount` | 32,768 | 4,000 |
| `maxPushConstantsSize` / `maxBoundDescriptorSets` | 256 / 8 | 256 / 32 |
| Optional: ray query, mesh shader, sparse binding | yes, yes, yes | no, no, yes |

The 1060's column is the `vulkaninfo` log of a real machine
(https://linux-hardware.org/?log=vulkaninfo&probe=021525201e).

**Decisions**

- **D1 One feature more than the roadmap's list:**
  `shaderSampledImageArrayDynamicIndexing`. The specification asks for it when
  a texture array is indexed by a push constant or a draw id. Not required:
  `descriptorBindingUpdateUnusedWhilePending`, because update-after-bind
  already allows writing a slot that no pending draw reads.
- **D2 A device that fails the check gives way to another GPU, never to a CPU
  device.** Many Linux desktops have lavapipe installed; an old GPU ends in an
  error that lists every device and what it lacks. Rejected: checking only the
  device picked by type, which fails on a laptop whose old discrete GPU sits
  beside a capable integrated one. A device whose type is only "other" does
  not keep a CPU device out.
- **D3 Optional features are recorded in `DeviceCaps` and not enabled.**

**Acceptance**

| Item | Result |
|---|---|
| Starts on lavapipe, printing its capabilities | **Verified live** |
| Starts on the RTX 5080, printing its capabilities | **Verified live** at `a03a17f`, driver 621.47: headless and `cargo xtask smoke` with validation; the integrated AMD GPU was listed and not chosen |
| A unit test covers the missing-feature error | **Proven by tests**; also **verified live** with a feature lavapipe lacks: headless and windowed print it and exit with 1 |
| Every golden image is unchanged | **Verified live**: 8 of 8 scenarios, with no re-bless |

**Review notes.** A plan challenge (Claude Opus) before any code found the tenth
feature, that a failing GPU would have given way to lavapipe, and vulkano's two
traps now in `KNOWLEDGE.md`. An independent review of the diff (GPT Sol) had
six findings, all fixed: a device of type "other" kept a CPU device out, the
texture count is only an upper bound, and four about tests and wording.

**Deferred ledger**

- **`--benchmark` exits with 0 when it cannot start**, as it did before. Every
  other way of starting exits with 1.

### M12.5 SpacetimeDB 2.6 to 2.16
**Status:** ✅ **Complete** (2026-12-25), in
[#35](https://github.com/nstoilov99/crusty-engine/pull/35).

**Goal:** the server stack on the current release, which has the asynchronous
calls between databases that M17 needs.

The module, the client SDK and the generated bindings are on 2.16.3, and
`PROTOCOL_VERSION` is 7. No game code had to change.
`cargo xtask host` starts a local server, publishes the module and ends;
`cargo xtask idc-check` proves a call between two databases.

**An existing database cannot be upgraded in place.** Publishing over it keeps
protocol 6 in it, because `init` runs on the first publish only, and every
client of protocol 7 refuses it. Publish under a new name, or wipe it, which
deletes its players. This holds for local databases, the editor's Play As
Listen Server and Maincloud. `cargo xtask host` reports it and names both ways.

**Decisions**

- **D1 The version is pinned with `=2.16.3`.** `"2.16"` resolves to 2.19.0,
  which fits neither the CLI nor the bindings. CI now builds the module and
  checks that the bindings were generated by the locked version.
- **D2 `host` ends and the server stays.** Rejected: a server in the
  foreground. It holds an agent's shell, and on Windows ending the CLI would
  leave the real server process behind.
- **D3 xtask's server has a directory of its own**, `.spacetime/<port>` in the
  checkout: data, signing keys, log and CLI config. The CLI's default server
  can be Maincloud, and a later login would lose the identity that owns a local
  database. Not under the target directory, where `cargo clean` would delete
  the players. The keys also say whether the server on the port is this one:
  `host` publishes to no other and stops no other. Its default port is 3100,
  so that it runs beside a server on SpacetimeDB's own 3000.
- **D4 `host` never wipes by itself.** Player rows are the saved game.
- **D5 `net_bots` counts disconnects the bots did not ask for** apart from the
  rest; churn disconnects on purpose.

**Load** on the agent machine (16 cores, server and bots together, data on
disk). Both columns ran on a 2.16.3 server, so they compare the module and the
client, not the server.

| Scenario | Bar | 2.6.1 | 2.16.3 |
|---|---|---|---|
| uniform-50, 60 s: round trip p50 / p95 | 39 / 75 ms | 8.4 / 17.4 ms | 8.4 / 14.8 ms |
| churn-100, 60 s: p50, the worse of two processes | 43 ms | 8.6 ms | 8.4 ms |
| thrash-50, 120 s: most swaps of one bot | 3 | 2 | 2 |
| Disconnects the bots did not ask for | 0 | 0 | 0 |

**Acceptance**

| Item | Result |
|---|---|
| The WASM parity suite passes | **Verified live**, with the other 17 tests against a live server |
| An asynchronous call between two databases works | **Verified live**: `cargo xtask idc-check`, three calls delivered, one refused, all four results back at the sender |
| `net_bots` stays within the bars | **Verified live**, see the table |
| `scripts/smoke_packaged.ps1` on Windows | **Verified live** at `dea627f` on the owner's PC, with `-Export` and then without: login, spawn, log markers, build stamp and the cleanup after a kill. Without `-Export` on a clean checkout it fails, because the client in `build/export` in git is from before networking |
| `server/publish.ps1` | **Verified live** in Windows PowerShell 5.1 up to the server's refusal of a foreign login, which it reports with exit code 1. A publish that succeeds: **not run** |
| `cargo xtask host` on Ubuntu and Windows | Ubuntu **verified live**: start, reuse, an old database, a wipe, a foreign server on the port beside a leftover pid file, a wrong CLI version, stop. Windows **verified live** at `1f37d85`: start with the output redirected in three ways, reuse, data kept over a restart, a wipe, a wrong CLI version, stop, and `idc-check` |

**Review notes.** A plan challenge (Claude Opus) before any code tried the
upgrade and the two-database call in a copy, and found that an old database
keeps its protocol, that the CLI's default server can be Maincloud, and that a
server in the foreground is fragile. An independent review of the
diff (GPT Sol) had 13 findings, all fixed. The worst three: a module name could
be read as `--delete-data`, a leftover pid file could make `host` publish to
another server or stop another program, and `cargo clean` deleted the
players. The first run on Windows found two bugs that no reviewer saw: `host`
never returned when its output was redirected, and `--stop` could not read the
server's pid file, which Windows locks.

**What M17 inherits**

- The receiving database runs `client_connected` and `client_disconnected`
  around every delivered call, with the calling database as the sender. Our
  `client_connected` would make an account for it.
- A call to a database that does not exist is retried for ever and never
  reaches `on_result`. Calls to other databases are not held up by it.
- Both databases must be on the same server.

**Deferred ledger**

- **Two ways to host locally.** `scripts/host_local.ps1`, the editor's Listen
  Server and its publish dialog used `server/publish.ps1` and a server with the
  user's own login. *Fixed in a PR of its own before M13: all three run
  `cargo xtask host`, and `publish.ps1` is for servers elsewhere.*
- **`wasm-opt` is not installed on the agent machine**, so the module is
  published without that optimisation.

### M12.6 Systems take `&World`
**Status:** ✅ **Complete** (2026-12-25), in
[#36](https://github.com/nstoilov99/crusty-engine/pull/36) and
[#37](https://github.com/nstoilov99/crusty-engine/pull/37).

**Goal:** the ECS API stops handing every system the whole world mutably,
which is what blocked running systems in parallel later.

`System::run` takes `&hecs::World`, `&mut Resources` and a `CommandBuffer`.
What adds or removes entities or components is queued and applied right after
the system. A system that arms something and works on it in the same frame does
the arming in `prepare`. How it works: `docs/ARCHITECTURE.md`, ECS section.

**Decisions**

- **D1 Our command buffer, not `hecs::CommandBuffer`.** That one cannot
  despawn a subtree and cannot reach `Resources`, and a spawned prefab has to
  register its physics body.
- **D2 Commands are applied after every system,** so the next one sees what it
  saw before this task.
- **D3 `prepare` is a step of its own.** Rejected: a separate arming system
  for each of the three. It would share its partner's state and need
  registration in both hosts. A deferred insert alone would start every
  machine one frame late.
- **D4 `structural()` is no conflict.** Commands never run beside another
  system, and half of PreUpdate marks transforms, so a flag that conflicts
  with everything would only cost ordering edges. Debug builds stop when a
  system with a descriptor queues commands without it.
- **D5 The stage and descriptor of a system that the hosts register live with
  the system,** in `stage()` and `descriptor()`. Both hosts and the test that validates their
  schedule had copies, and the test's copy had fallen behind.
- **D6 Scripts act in entity order.** They followed hecs' archetype order,
  which changes whenever a component comes or goes, so two graphs that write
  the same entity could swap from one frame to the next.

**Time** of `run_schedule` on the main thread, median per frame, headless on
the agent machine, against the state before #36:

| Scene | Before | After #37 | |
|---|---|---|---|
| greybox, 3 runs | 26.5 µs (25.9 to 28.1) | 26.5 µs (26.0 to 27.3) | the same |
| greybox and 1,000 falling bodies, 3 runs | 621 µs (621 to 631) | 633 µs (631 to 637) | +1.9% |
| main and 40 animated characters, 8 runs | 394 µs (376 to 405) | 398 µs (379 to 412) | +0.8%, inside the spread |

**Acceptance**

| Item | Result |
|---|---|
| No system receives `&mut World` | **Proven by the compiler**: the trait's signature |
| Golden images unchanged, all tests pass | **Verified live**: `cargo xtask verify` without a re-bless, `cargo xtask smoke` |
| Schedule validation runs in CI | **Proven by tests**: `gameplay_systems_validate_against_the_host_schedule`; the smoke run starts both hosts, which validate too |
| Schedule time within 5% with `--stress-anim 300` | **Verified live** on the RTX 5080, three runs each in turn: median 484.0 µs before (`2ff6f6b`), 485.2 µs after (`9ce76d8`), +0.2%; 90% of frames below 569 and 571 µs |

**Review notes.** Reviewed by an independent agent (GPT Sol), once per PR; no
blocker. It found descriptors that had been incomplete since before this task,
now corrected: the physics step writes `Velocity`, the three animation systems
read `EditorState`, input writes its events, audio reads the asset manager.

**Deferred ledger**

- **`&mut Resources` is still exclusive.** Running systems in parallel needs
  access per resource first. The descriptors list it, but nothing checks the
  lists, and `EnhancedInputSystem` takes the resources it declares as read out
  of `Resources` for the length of its run.

### M13.1 One command measures the gate
**Status:** ✅ **Complete** (2026-12-25), in
[#40](https://github.com/nstoilov99/crusty-engine/pull/40).

**Goal:** every number of the M13 gate comes from one repeatable command,
before anything is optimised.

`cargo xtask server-gate` starts a new local server with 2,000 offline players
for each scenario, plays it with bots, and prints the gate table with a verdict
on each line. How to use and read it: `KNOWLEDGE.md` ▸ Server Gate Gotchas.

**Decisions**

- **D1 Tick time and rate come from the module's log.** Rejected: the host's
  `/v1/metrics`, whose histogram steps are 25, 50 and 100 ms and which has no
  maximum. The roadmap wanted the rate from the bots, but a bot cannot see a
  tick that moves nobody.
- **D2 One window of wall-clock time for all.** Server and bots share the
  machine, so a player's age needs no estimate of the clock offset.
- **D3 A run is void when the machine was not its own:** the bots sent more
  than 1% of their inputs late, or other programs used more than half a core in
  some minute. The second rule came from the first baseline: another session
  compiled beside it, and ticks took three to five times as long.
- **D4 The server is stopped at 16 GiB.** Today it queues without limit what it
  cannot send, about 13 GiB a minute in the hotspot.
- **D5 Bots must have at least 90% of their inputs due (churn 75%).** A server
  that is slow to let players in has less to do, and would pass for that.
- **D6 `run_scenarios.ps1` and `tick_stats.ps1` are gone.** The command does
  both, on Linux too.

**Baseline** on the agent machine (Ryzen 7 9700X, 8 cores), two runs of
3 minutes each with nothing else running, both shown:

| | Bar | uniform-250 | hotspot-250 |
|---|---|---|---|
| Ticks per second, worst minute | 19.5 | **10.1 / 10.0** | **2.5 / 2.8** |
| `move_tick` p95 | 35 / 40 ms | **62 / 66 ms** | **283 / 245 ms** |
| `move_tick` maximum | 50 ms / none | **72 / 83 ms** | 330 / 290 ms |
| Round trip p50 | 40 / 60 ms | **65 / 74 ms** | **no ping answered in 2 s** |
| Round trip p95 | 80 / 150 ms | **105 / 110 ms** | **the same** |
| Age of visible players p95 | none / 250 ms | 171 / 174 ms | **38 / 37 s** |
| Server CPU | none | 2.4 / 2.4 cores | 5.5 / 5.6 cores |
| Bot CPU | none | 6.1 / 6.1 cores | 10.0 / 10.0 cores |

- **uniform-250:** a tick takes a little more than its 50 ms, so every second one
  is skipped. When other programs take cores as well, the rate falls to 2: a
  late tick applies up to four inputs of each player, and so is later still.
- **hotspot-250** ended at the memory limit after 80 to 90 s. Bots and server
  together fill the machine there: about 1% of the inputs were late.
- **Regression scenarios pass:** churn-100 round trip p50 10.3 / 12.3 ms (43 ms
  allowed), thrash-50 at most 2 swaps (3 allowed). So does uniform-100, which is
  not part of the gate: 20 ticks/s, p95 12 ms.

**Acceptance**

| Item | Result |
|---|---|
| Runs unattended on Ubuntu and prints the full table, today's failures in it | **Verified live** |
| The same on Windows | **Verified live** on the owner's PC (`cbae781`), with short runs: uniform-50, churn-20 and hotspot-30 for a minute each, a process of bots that is killed, and nothing left behind. Every bar held but one: the runs count as **void**, because that PC's background programs use 1.3 cores when nothing runs, and 0.5 are allowed. So the gate itself runs on the Ubuntu machine |
| Two runs agree within noise | **Yes**, for undisturbed runs: ticks per second within 2%, `move_tick` p95 within 7%, round trip p50 within 4 ms at up to 100 players and 10 ms at 250. In hotspot-250, which ends at the memory limit, they differ by 10% and 15%. Runs disturbed by other programs were void |

**Review notes.** A plan challenge (GPT Sol) before any code had 11 findings. A
review of the diff (Claude Opus) had 14, and four more on the fixes; all are
fixed. The worst: on Windows the server is the third process of a chain, and the
command measured the first two, so its memory limit would never have acted.

**Deferred ledger**

- **The bots do not report prediction error**, which M13.3 compares: they lack
  the client's prediction. *Added in M13.2.*
- **Server memory grew by 16% in 3 minutes of uniform-250** (720 to 838 MiB).
  The soak allows 10% in 30 minutes, so M13.4 needs an answer to what grows.

### M13.2 Tick cost
**Status:** ✅ **Complete** (2026-12-25), in
[#46](https://github.com/nstoilov99/crusty-engine/pull/46).

**Goal:** `move_tick` does work only for players who need it.

**Decisions**

- **D1 The module is built with `opt-level = 3`.** Alone it takes a motion step
  in WASM from 62 to 13 µs, about what native code needs, and uniform-250 from
  10 to 20 ticks per second.
- **D2 `held_intent` is the list of players online.** It had a row per player
  who ever moved, and is private. Rejected: an `online` column with an index on
  the public `player` table (a protocol bump, and M13.3 splits that row), and a
  new table (the same rows twice, and SpacetimeDB cannot remove one again).
- **D3 A player at rest is not stepped**, by the rule the client's prediction
  stands still by: grounded, no velocity, no input. Whoever comes online or is
  put somewhere is stepped for one second all the same, because the ground may
  have changed.
- **D4 Collision queries do not allocate, and skip triangles beside the sweep.**
  Worth 7% of a walking step. Most of the rest is the f64 cast against
  triangles that are really hit, and that stays.
- **D5 The bots run the game's prediction**, which moved to `game_client_net`,
  and not a copy of it.

**Result** on the agent machine, two runs of 3 minutes each:

| | Bar | uniform-250 before | after | hotspot-250 before | after |
|---|---|---|---|---|---|
| Ticks per second, worst minute | 19.5 | 10.1 / 10.0 | **20.0 / 20.0** | 2.5 / 2.8 | 10.8 / 11.4 |
| `move_tick` p95 | 35 / 40 ms | 62 / 66 ms | **10.6 / 10.2 ms** | 283 / 245 ms | 64 / 64 ms |
| `move_tick` maximum | 50 ms / none | 72 / 83 ms | **22 / 22 ms** | 330 / 290 ms | 107 / 94 ms |
| Round trip p50 | 40 / 60 ms | 65 / 74 ms | **38.1 / 39.9 ms** | none in 2 s | the same |
| Round trip p95 | 80 / 150 ms | 105 / 110 ms | **50.8 / 49.9 ms** | none in 2 s | the same |
| Predictions corrected | none | | 1.9 / 1.0% | | 100%: 34 s behind |

- **uniform-250 holds every bar**, the round trip p50 by a hair.
- **hotspot-250 still ends at the memory limit**, now after 70 s: a faster server
  sends more, and it cannot send that much. That is M13.3's.
- **For M13.3 to compare:** nearly every correction is a move without an input
  and is a jump of 0.20 m (p95). uniform-100 has 0.2 / 2.2%, thrash-50
  0 / 0.9%, churn-100 0.8 / 0.9% (0.54 to 0.59 m, falls after a teleport
  among them). The share probably depends on how the bots' clocks fall against the
  tick: two runs of the same server differ by up to two points.

**Acceptance**

| Item | Result |
|---|---|
| WASM parity suite and collision battery unchanged | **Pass** |
| uniform-50 with 2,000 offline players within 10% of none | **Yes**, three alternating runs each: median tick 1.39 against 1.35 ms (+3%), p95 1.85 against 1.71 ms (+8%) |
| The gate table before and after | Above |
| All live tests | **20 of 20** |

**Review notes.** A plan challenge (Claude Opus) had 13 findings before any code:
death would have dropped a player from the list that respawns them, and players
connected during an update would have frozen. A review of the diff had seven; the
worst was real: a player put into the ground counted as resting after the first
step and stayed there.

**Deferred ledger**

- **uniform-250 has a round trip p50 of up to 39.9 ms, with 40 allowed.** M13.3
  sends less; if that does not lower it, M13.4 has no room.

### M13.3 Replication writes
**Status:** ✅ **Complete** (2026-12-25), in
[#47](https://github.com/nstoilov99/crusty-engine/pull/47).

**Goal:** a player's input costs the server one small private write, and each
subscriber receives only what it can use.

**Decisions**

- **D1 An input is one insert into a private table.** It used to rewrite the
  public `player` row, and so was a message to everybody near: in a crowd of 250,
  1.25 million messages a second. `submit_inputs` takes all inputs a client has at
  the moment. Rejected: collecting two or three on purpose, which saves calls and
  adds 50 to 100 ms to each input.
- **D2 A player is three rows** (protocol 8): `player` (who it is, hp; rarely
  changes), `player_pos` (34 bytes, each tick, for everybody near) and
  `own_player` (exact motion state, ack, mana; for its owner). Positions are
  rounded to 1/1024 m, the simulation stays exact.
- **D3 The client turns compression and "confirmed reads" off**, both defaults of
  the SDK. Compression alone cost uniform-250 two thirds of its round trip.
- **D4 The far tier stays.** The roadmap wanted 5 to 10 Hz; it has been slower
  since M8, at most once a second and only after 2 m.
- **D5 Not needed: `player_pos` as an event table, or one row per cell and tick.**
  Both send less and were held ready for the hotspot, which holds without them.

**Result** on the agent machine, runs of 3 minutes each, all shown:

| | Bar | uniform-250 after M13.2 | now | hotspot-250 after M13.2 | now |
|---|---|---|---|---|---|
| Ticks per second, worst minute | 19.5 | 20.0 / 20.0 | 20.0 / 20.0 / 20.0 | 10.8 / 11.4 | **20.0 / 20.0** |
| `move_tick` p95 | 35 / 40 ms | 10.6 / 10.2 ms | 6.7 / 6.7 / 6.9 ms | 64 / 64 ms | **5.9 / 6.0 ms** |
| `move_tick` maximum | 50 ms / none | 22 / 22 ms | 7.4 / 7.4 / 7.5 ms | 107 / 94 ms | 6.7 / 6.5 ms |
| Round trip p50 | 40 / 60 ms | 38.1 / 39.9 ms | **4.1 / 4.1 / 4.1 ms** | none in 2 s | **4.1 / 4.1 ms** |
| Round trip p95 | 80 / 150 ms | 50.8 / 49.9 ms | **10.5 / 10.6 / 10.5 ms** | none in 2 s | **10.6 / 10.6 ms** |
| Others each client has | none / 200 | 44 | 44 | | 249 |
| Age of visible players p95 | none / 250 ms | | 56 ms | | 55 ms |
| Predictions corrected | none | 1.9 / 1.0% | 0.3 / 0.5 / 0.1% | 100% | 0.1 / 0.2% |
| Server CPU | none | 3.0 cores | 0.6 cores | | 0.6 cores |

- **Every bar holds in all 11 runs.** These are shorter looks: M13.4 decides.
- **About 4 ms is the least the bots can measure**, since they look every 2 ms.
- After dispersing, hotspot-250 holds the uniform bars.
- churn-100: round trip p50 4.1 ms (43 allowed), 0.8% corrected. thrash-50: 1 swap
  (3 allowed), 0.8 / 0.0%. uniform-100: 0.8 / 1.6%, before 2.2 / 0.2%.
- Server memory in uniform-250 changed by +4, -4 and +5% in 3 minutes, before
  +14 and +17%.

**Acceptance**

| Item | Result |
|---|---|
| Two clients play together: movement, combat, respawn | **Verified live with two standalone clients** on Linux, software rendering, by script: one walked and was seen by the other, killed it with four Firebolts, and both showed hp, death and the respawn. **Not run with packaged clients on Windows** |
| Prediction error does not rise against M13.2 | **Lower**: 0.1 to 0.5% against 1.0 to 1.9% |
| The gate table before and after | Above |
| All live tests | **23 of 23**, three of them new |

**Review notes.** A plan challenge (Claude Opus) had 12 findings before any code:
positions joined to their player too late would have shown a dead player alive, and
the own player would have vanished after a teleport. A review of the diff (Claude
Opus) had seven, all fixed: the guard against repeated inputs was right, but no
test proved it. The two-client check found that a standalone game never drew the
characters of players, on `main` too; that is fixed in [#48](https://github.com/nstoilov99/crusty-engine/pull/48).

**Deferred ledger**

- **A client in a crowd of 250 receives about 340 KB/s** (computed), uncompressed.
  Fine on a local network, much for the internet. An event table for positions
  would halve it.
- **`own_player` can be read by others**, who have to ask for it. The module's row
  filters are still marked unstable.
- **One call may carry up to 32 MiB of inputs.** Eight are kept, but reading the
  rest stalls the tick. A limit belongs in front of the module, before it is
  public.
- **An existing database must be wiped** (`--wipe`): columns were removed.

### M13.4 The gate
**Status:** ✅ **Complete** (2026-12-26), in
[#49](https://github.com/nstoilov99/crusty-engine/pull/49).

**Goal:** a decision, written down.

**Decision: go.** One SpacetimeDB database holds 250 players, and shows all of
them to each other in one place. Every bar holds in every run. So:

- **An area holds 250 players.** No crowd has to be split by layering, the far
  tier stays as it is, and M17 keeps its place after M13.
- **No native movement worker.** The roadmap asks for one only if a bar fails.
  Our code in WASM is still the largest part of a tick, 57 and 63% of it in two
  profiles of uniform-250. But a tick takes 6 of its 50 ms, so there is little
  to gain now.
- **250 is what was decided on, not where it ends.** With 500 players
  uniform and hotspot held their bars too, in one run of 3 minutes each. That is
  a look and no gate.

**The bars** are defined in `tools/xtask/src/server_gate.rs`. The tables below
record them as they were for this run.

**Setup:** the Ubuntu agent machine (Ryzen 7 9700X), server and bots on the same
machine, 50 bots per process, production collision, inputs at 20 Hz, a new
database with 2,000 offline players for each run. Runs of 10 minutes after 60 s
to warm up. Every bar must hold in all three; nothing is averaged.

| uniform-250 | Bar | Run 1 | Run 2 | Run 3 | Soak, 30 min |
|---|---|---|---|---|---|
| Ticks per second, worst minute | 19.5 | 20.0 | 20.0 | 20.0 | 20.0 |
| `move_tick` p95 | 35 ms | 6.3 ms | 6.4 ms | 6.3 ms | 6.3 ms |
| `move_tick` maximum | 50 ms | 7.5 ms | 7.1 ms | 7.0 ms | 7.2 ms |
| Round trip p50 | 40 ms | 4.1 ms | 4.1 ms | 4.1 ms | 4.1 ms |
| Round trip p95 | 80 ms | 10.5 ms | 10.5 ms | 10.5 ms | 10.5 ms |
| Memory growth | 10% (soak only) | 8.9% | 3.1% | 10.9% | 7.1% |

| hotspot-250 | Bar | Run 1 | Run 2 | Run 3 |
|---|---|---|---|---|
| Ticks per second, worst minute | 19.5 | 20.0 | 20.0 | 20.0 |
| `move_tick` p95 | 40 ms | 5.7 ms | 5.7 ms | 5.8 ms |
| Round trip p50 | 60 ms | 4.1 ms | 4.1 ms | 4.1 ms |
| Round trip p95 | 150 ms | 10.3 ms | 10.4 ms | 10.4 ms |
| Others each client has, least | min(N − 1, 200) | 249 | 249 | 249 |
| Their age p95 | 250 ms | 55 ms | 55 ms | 55 ms |
| 20 s after dispersing: ticks per second | 19.5 | 20.0 | 20.0 | 20.0 |
| 20 s after dispersing: `move_tick` p95 | 35 ms | 6.3 ms | 6.8 ms | 6.5 ms |
| 20 s after dispersing: `move_tick` maximum | 50 ms | 6.8 ms | 7.2 ms | 6.9 ms |
| 20 s after dispersing: round trip p50 | 40 ms | 4.1 ms | 4.1 ms | 4.1 ms |
| 20 s after dispersing: round trip p95 | 80 ms | 10.0 ms | 10.6 ms | 10.5 ms |

| Others | Bar | Run 1 | Run 2 | Run 3 |
|---|---|---|---|---|
| churn-100, round trip p50 | 43 ms | 4.1 ms | 4.1 ms | 4.1 ms |
| thrash-50, most interest swaps in 2 min | 3 | 1 | 1 | 1 |
| Unexpected disconnects, all scenarios | 0 | 0 | 0 | 0 |
| Pings returned, all scenarios | 99% | 100% | 100% | 100% |

- Run 3 of churn-100 and thrash-50 was taken again. Another session compiled on
  the machine, so the command declared both void and ended with `FAILED`, though
  both had held their bars. No other run of this gate was repeated.
- **Memory: no steady leak, and what grows is not known.** The figure compares
  two single samples of a value that jumps by 25 MiB within 30 s, so a short run
  can read above 10%, as run 3 does. An hour of uniform-250 says more: from 444 to 494
  MiB in the first five minutes, and after that the mean of every ten minutes is
  between 467 and 481 MiB, a little higher at the end than in the middle. No 30
  minutes of that part grew by more than 5%. The ticks stay the same from the first minute
  to the last (median 5.7 to 6.0 ms).
- With 500 players: `move_tick` p95 13.4 ms spread out and 12.1 ms in one
  place, round trip p95 24.6 and 31.2 ms, 499 others visible.

**Found by the soak: players got stuck.** The first full gate held every bar as
well, but its ticks rose from 6 to 9 ms in 30 minutes. The server was not the
reason: half of the bots stood still, stuck on slopes for good, and a blocked step
costs twice as much. That was a bug of the shared movement code, older than M13,
and is fixed in [#50](https://github.com/nstoilov99/crusty-engine/pull/50). The
tables above are from the gate that was run again after it.

**Acceptance**

| Item | Result |
|---|---|
| The three-run tables, the soak result and the decision | **Verified live**, above |

The tables were measured at commit `0f50fd2`. What came later does no extra work
in a normal tick: the check of who is online keeps the inputs of walking players
and runs once, in the first tick after a start (#46); the push that frees a
sunk player ends earlier (#50); the bots stop on a panic and are passed the size
of their square. The final tree passed the 23 live tests, and short runs of uniform-50 and
hotspot-50 passed after the last change to the bots.

**Review notes.** An independent agent (Opus) compared every number with the raw
output, found the tables right and the decision to follow, and found these, all
fixed: the WASM share was given as 60 to 68%, because frames of libc, which have
no symbols, were counted as ours; the memory of the single runs was left out;
some bars after dispersing were missing here, where they now stand; and
ARCHITECTURE.md still named the roadmap section that this task removed.

**Deferred ledger**

- **Server and bots share one machine, so the network is not in these numbers.**
  Round trips of real players add their own way to the server. Hosting is
  chosen at the end of M17.
- **What makes the server's memory rise in its first minutes** is not known. It
  matters again when a server runs for days (M17).
- **The gate runs on the Ubuntu machine only.** The owner's PC has background
  programs that use 1.3 cores, and the command allows 0.5.
- **An existing database must be wiped** (`--wipe`): a column of `metrics` got a
  new name.

---

## M14: Renderer foundation and GPU-driven rendering

### M14.1 Scenes and numbers of the old renderer
**Status:** ✅ **Complete** (2026-12-26), in [#52](https://github.com/nstoilov99/crusty-engine/pull/52) (the windowed benchmark
goes), [#53](https://github.com/nstoilov99/crusty-engine/pull/53) (scenario fields), [#54](https://github.com/nstoilov99/crusty-engine/pull/54) (bench worlds), [#55](https://github.com/nstoilov99/crusty-engine/pull/55) (counters)
and [#56](https://github.com/nstoilov99/crusty-engine/pull/56) (scenes, goldens, baseline).

**Goal:** the gate can be measured, and what it compares with exists before
anything is replaced. Nothing is drawn differently, but for what stood in the
last 7 cm of the view (below).

**The old renderer on the RTX 5080** (floor preset, 1080p; `reference_ssao` with
`floor_ssao`). The numbers `bench --check` compares with are in
`benchmarks/baseline-5080.json`.

| p50 / p99 in ms | `bench_10k` | `bench_100k` | `reference_ssao` | `bench_empty` |
|---|---|---|---|---|
| Main thread (`cpu_ms`) | 6.74 / 7.11 | 77.77 / 79.75 | 0.202 / 0.232 | 0.137 / 0.166 |
| Recording (`record_ms`) | 4.02 / 5.51 | 6.34 / 6.92 | 0.195 / 0.214 | 0.144 / 0.168 |
| GPU, whole frame | 0.241 / 0.256 | 1.25 / 1.35 | 0.559 / 0.632 | 0.141 / 0.141 |
| GPU geometry | 0.080 / 0.096 | 0.418 / 0.514 | 0.051 / 0.064 | 0.008 / 0.008 |
| GPU shadow | 0.034 / 0.034 | 0.697 / 0.699 | 0.004 / 0.004 | 0.003 / 0.003 |
| GPU ssao | none | none | 0.344 / 0.404 | none |
| GPU ssao_blur | none | none | 0.031 / 0.031 | none |
| GPU lighting | 0.064 / 0.065 | 0.068 / 0.069 | 0.066 / 0.067 | 0.067 / 0.067 |
| GPU bloom | 0.047 / 0.047 | 0.049 / 0.050 | 0.047 / 0.047 | 0.048 / 0.048 |
| GPU composite | 0.009 / 0.009 | 0.009 / 0.009 | 0.009 / 0.009 | 0.009 / 0.009 |
| GPU ui | 0.005 / 0.005 | 0.005 / 0.005 | 0.005 / 0.005 | 0.005 / 0.005 |

| Per frame, along the measured path | `bench_10k` | `bench_100k` | `reference_ssao` |
|---|---|---|---|
| Draw calls | 1,882 to 1,997 | 2,000 | 6 |
| In the camera's view: instances | 2,250 to 5,231 | 22,371 to 51,278 | 16 |
| In the camera's view: triangles | 81,540 to 194,832 | 819,384 to 1,895,388 | 49,280 |
| In the shadow map: instances | 10,000 | 100,000 | 25 |
| In the shadow map: triangles | 369,864 | 3,693,036 | 49,388 |
| GPU memory in `verify` | 152 MB | 189 MB | 134 MB |

- **The gate can be met.** A frame without instances costs 3.6% of
  `bench_10k`'s record time. The owner would have been asked at 15%; M14.5 has
  to come below 25%.
- **The main thread is the larger cost at 100,000 instances:** it culls and sorts
  every one. M14.5 takes both off it.
- **`record_ms` has the submission in it now**, where vulkano checks every
  resource again. That adds about 0.05 ms to the small scenes (`locomotion` p50
  from 0.137 to 0.182 ms).

**Decisions**

- **The worlds are generated,** not files: 100,000 entities in a scene file would
  be megabytes that nobody reads. Tests pin the generator, its files and the
  camera paths.
- **Culling reaches the far plane.** It was the difference of two nearly equal
  floats and lay at 999.93 m instead of 1,000, so 7 of 42,468 instances were
  missing in the captured frame of `bench_100k`. Fixed here, before the tag, so
  that M14 is not compared with a rounding error. The times above were measured
  just before that.
- **SSAO in `floor_ssao` has a bias of 0.0005.** With the default, 0.025, it
  changes not one pixel, and the golden would have held it to nothing. The
  review found it.
- **`tests/visual/pre-m14/` stands beside the goldens** and is not a field of a
  scenario: a task cannot drop the comparison by editing its own scenario.
- **`bench_100k` has 320 frames,** a third of the others. With 960 the whole
  bench took 31 minutes, 20 of them on this scene.

| Acceptance | |
|---|---|
| `verify` passes with the new scenarios, existing images unchanged | ✅ Verified live on lavapipe: 35 images identical |
| The old renderer's numbers | ✅ Above |
| The old renderer fails the 4 km comparison | ✅ Verified live: 1.92% of the pixels are off by more than 2, the limit is 0.05%. That is not precision alone: the shadow box is ±50 m around the world's origin, so 4 km away nothing has a shadow. At 8 m it is 0.29%, because the shadow map's texels fall elsewhere |
| A counter above its limit fails, with and without `--bless` | ✅ Test |
| The counters are the same on Windows | ✅ Verified live on the RTX 5080 under Windows: every counter of the three new scenarios and `greybox`, the fingerprint among them |

**Review:** an independent agent read all five branches before they were opened,
and the PRs had the usual three reviewers.

**Deferred ledger**

- **SSAO at its default bias does nothing** beyond 1.5 m, for everyone who turns
  it on. In *Open follow-ups*, for M15.
- **What `tests/visual/pre-m14/` holds is not itself checked:** a deleted image is
  seen only in the diff of the PR that deletes it.
- **Off Linux the size of a capture is not checked** when a scenario has a preset.

### M14.2 Position from depth
**Status:** ✅ **Complete** (2026-12-26), in [#57](https://github.com/nstoilov99/crusty-engine/pull/57) (reversed depth), [#58](https://github.com/nstoilov99/crusty-engine/pull/58) (the
frame packet carries the camera and the light) and [#59](https://github.com/nstoilov99/crusty-engine/pull/59) (position from
depth).

**Goal:** the picture does not depend on where in the world it is taken.

**What changed**

- **Reversed depth:** 1 at the near plane, 0 at the far one. In `bench_100k` far
  boxes were drawn over nearer ones before; that is gone.
- **No position target.** Lighting and SSAO rebuild the position from depth,
  relative to the camera, with matrices from one uniform buffer per ring slot.
  The G-buffer is 8 bytes per pixel smaller: 16.6 MB at 1080p.
- **The camera is subtracted first** in the vertex shaders, so no large numbers
  meet. Simulation, instance data and culling stay absolute.
- **The shadow box follows the camera** in whole texels. Before, only what stood
  within 50 m of the world's origin had a shadow. The other side of it is in the
  ledger.

**Precision**

| | Before | Now | Limit |
|---|---|---|---|
| Reference scene at 4 km against the origin: pixels off by more than 2 | 1.92% | 0.008% | 0.05% |
| Position rebuilt from depth at 400 to 600 m, largest error | none (a target with steps of 25 to 50 cm) | 0.12 mm on lavapipe, 4.5 mm on the RTX 5080, consistent with corners rounded to 1/256 pixel (CRU-146) | 1 cm (the test holds software rasterizers such as lavapipe to 1 mm) |

**On the RTX 5080** (p50 in ms, `pre-m14` measured twice in the same session)

| | Before (two runs) | Now (two runs) |
|---|---|---|
| `reference_ssao`: geometry, SSAO, blur, lighting | 0.051, 0.344, 0.031, 0.066 | 0.041, 0.142, 0.031, 0.036 |
| their sum | 0.493 / 0.493 | 0.250 / 0.251 |
| `bench_10k`: geometry, lighting (it has no SSAO) | 0.080, 0.064 | 0.068, 0.022 |
| their sum | 0.145 / 0.145 | 0.090 / 0.090 |
| whole GPU frame, `reference_ssao` and `bench_10k` | 0.559 and 0.242 | 0.317 and 0.188 |

CPU times did not move, and `bench --check` passes. Measured at `fca8a16`, in the
order old, new, old, new; a later shader fix adds one multiplication per vertex
(#59 has the check of that).

**Decisions**

- **The background is black and has no occlusion.** Before, such a pixel read a
  position of zero, which SSAO took for the world's origin: it darkened edges
  that stand against the sky. Lighting came out black there on lavapipe, but
  through the normal of a cleared pixel, which GLSL leaves undefined.
- **`reference_ssao` may differ from the pre-M14 image by 0.1% of its pixels**
  instead of 0.05%. The owner approved that for this one comparison on 2026-12-26
  (#59). The cause is the point above: 1,376 pixels (0.066%) differ, nearly all
  along one ramp against the sky, and with the old rule put back 95 do.
- **The scenario at 4 km moves the scene by 3,999.98 and 4,000.00 m,** the nearest
  whole number of shadow texels along the light's axes. Other offsets put the
  texels elsewhere on the scene, which is not a question of precision.

| Acceptance | |
|---|---|
| The reference scene at 4 km against the golden at the origin | ✅ Scenario `reference_ssao_4km` |
| That comparison fails without SSAO, and without shadows | ✅ Test: 6,964 and 31,384 pixels, where 1,036 are allowed |
| Positions at about 500 m within 1 cm | ✅ Test, at the centre of each pixel; software rasterizers such as lavapipe held to 1 mm |
| Particles in front of and behind a box, a debug line on a floor | ✅ Scenario `depth_order` |
| Each changed image explained | ✅ In the three PRs |
| The G-buffer is 8 bytes per pixel smaller | ✅ Four colour targets instead of five |
| The sum of geometry, lighting, SSAO and blur is not above the old renderer's | ✅ 0.25 ms against 0.49 |

**Review:** independent agents read each of the three branches before it was
merged, and the PRs had the usual three reviewers.

**Deferred ledger**

- **From further than about 50 to 100 m a scene has no shadows,** also one at the
  origin, which had them from any distance before: the box is ±50 m around the
  camera. While the camera moves, shadows appear and go along that line. M15's
  cascades replace the box.
- **Grid, particles and debug lines still compute in world space,** so they shake
  far from the origin (M16, as planned).
- **The camera's direction comes from an absolute target** one metre ahead, which
  a float rounds to 0.24 mm at 4 km: up to 0.23 pixels at 1080p, about one at
  16 km. For M16: take the rotation from the forward vector.
- **SSAO that samples beyond the screen's edge reads the opposite edge.** As it
  was; for M15, with the lighting.

### M14.3 Shared geometry
**Status:** ✅ **Complete** (2026-12-26), in [#60](https://github.com/nstoilov99/crusty-engine/pull/60) (whoever reads a mesh holds
it) and [#61](https://github.com/nstoilov99/crusty-engine/pull/61) (shared blocks).

**Goal:** all meshes live in a few large buffers, so one draw can reach many
of them.

**What changed**

- **Blocks:** 262,144 vertices (20 MiB) and 1,048,576 indices (4 MiB) each, in
  device memory only. A full pool gets another block, a mesh larger than a block
  gets one of its own, and an emptied block is freed.
- **A mesh's memory belongs to its `Arc<MeshGeometry>`.** The mesh's slot, every
  packet and every preview pass that draws it hold one, and a packet is dropped
  only when its frame is done on the GPU. The range is free when the last one
  goes. No frame counter, no time-out.
- **Uploads** wait in the `GeometryStore`, not in a packet, so a dropped packet
  loses none. They hold their mesh weakly: one that is unloaded before its copy
  is not copied. Staging memory is each mesh's own and freed once the copy's
  fence has signalled.
- **`cargo xtask smoke` has a third run,** `world`: the game with the greybox
  scene, whose cells are streamed out and in again while it draws.

**Memory.** `verify` counts 12 to 25 MB more per scene: a block is 25 MB, and none
of the scenes fills one. The space is there for the next meshes.

**On the RTX 5080:** the frame times against the renderer of M14.2 are in the
description of [#61](https://github.com/nstoilov99/crusty-engine/pull/61).

**Decisions**

- **The copy is a submission of its own,** just before the frame's, and not a part
  of the frame's command buffer as planned. So it also runs for a frame that is
  not drawn, and the renderer knows nothing of it. Later submissions see the
  copy, because vulkano starts each command buffer with a barrier for the buffer
  ranges it uses.
- **A preview leaves out a mesh whose copy is not done.** It may be submitted
  before the frame that makes the copy. The mesh appears a frame or two later.

| Acceptance | |
|---|---|
| Images unchanged, byte for byte | ✅ All scenarios; only the memory counter moved |
| No reuse while a packet, a preview or a frame holds the range | ✅ Test that a range is free only after its last holder. That each of them holds it until the GPU is done was checked by reading (#60) |
| A range given to another mesh while its upload waits ends with the second mesh | ✅ Test on a device, read back |
| Staging memory is not reused early | ✅ It is never reused: freed after its fence |
| No overlap in a long random run; an emptied block is given back | ✅ Tests, 20,000 steps |
| The greybox world loaded, drawn and unloaded twice gives its bytes back | ✅ `streaming_acceptance` |
| A smoke run that streams cells, with the validation layer | ✅ 47 cells in and 18 out, no message, nothing refused. The run has the layer's synchronisation checks off. With them on, once by hand, nothing was reported about a mesh; with vulkano's barrier taken out they reported 97 reads before the copy was done |

**Review:** independent agents read both branches before they were merged, and the
PRs had the usual three reviewers.

**Deferred ledger**

- **A minimised window keeps the meshes of its last frames** until it draws again:
  three packets of the main window, one frame's previews of a float window.
- **Gaps are not closed.** A block with one small mesh left in it stays. Out of
  scope for M14; `verify`'s memory counter would show it.

### M14.4 Bindless materials
**Status:** ✅ **Complete** (2026-12-27), in [#69](https://github.com/nstoilov99/crusty-engine/pull/69) (one renderer) and [#70](https://github.com/nstoilov99/crusty-engine/pull/70) (the
material table).

**Goal:** changing the material is an index, not a descriptor set.

**What changed**

- **One descriptor set holds all materials:** a sampler, a buffer of
  parameters and an array of textures. An instance carries its material's index,
  so there is one draw for each mesh. `bench_10k` went from about 2,000 draws to
  100.
- **The set is never changed.** A new, changed or reloaded material makes a new
  one, and each packet carries the set its indices belong to.
- **Texture and `.material` changes reach the viewport.** Only those of a
  `.matinst` did before. A file that cannot be read leaves the material as it was, with a
  message in the Console.
- **Shader reload reaches the viewport.** The editor had two renderers, and a
  changed shader went to the one that does not draw. That one is gone, with
  its GPU memory: about 37 MB in the editor's scenarios.

**On the RTX 5080** (p50 in ms, `bench_10k`, against `pre-m14` in the same session)

| | Before M14 | M14.3 | M14.4 |
|---|---|---|---|
| Main thread (`cpu_ms`) | 6.67, 6.68 | 6.65, 6.67 | 5.78, 5.76 |
| Recording (`record_ms`) | 3.96, 3.98 | 3.58, 3.59 | 0.338, 0.339 |
| GPU, whole frame | 0.241, 0.240 | 0.183, 0.183 | 0.187, 0.187 |
| GPU geometry | 0.080, 0.080 | 0.064, 0.064 | 0.060, 0.060 |
| GPU shadow | 0.033, 0.033 | 0.034, 0.034 | 0.043, 0.043 |

**Decisions**

- **vulkano does not know the table's textures.** Its checked draws list every
  texture of a set again for each draw: 14 ms for 64 draws and 1,000 textures,
  measured before the rest was built. So the table is written past vulkano's
  checks and holds the textures itself, the draw that uses it is `unsafe`,
  and the G-buffer pass states the barrier that vulkano would have made.
- **At most 4,096 textures.** The materials whose textures no longer fit get the
  fallback's, and an error names them.
- **Two device features are no longer required** (partially bound descriptors and
  update after bind): the table is written once, in full.

| Acceptance | |
|---|---|
| Images unchanged, byte for byte | ✅ All scenarios |
| `bench_10k` binds one material set in the geometry pass | ✅ Counter: 970 to 988 before, 1 now |
| A texture replaced and a factor changed while a frame that shows it is queued; a missing texture shows the fallback | ✅ Tests |
| Editor: a changed shader, a reloaded texture and a changed `.matinst` appear in the viewport | ✅ Live, with captures in the PRs |
| Editor GPU memory falls by the second renderer's targets | ✅ Memory counters of the editor scenarios |
| Record time of `bench_10k` not above M14.1's | ✅ 8.5%: 0.34 ms against 3.96 (RTX 5080) |

**Found on the way:** a run with the validation layer's synchronisation checks,
which no gate does, showed that the lighting pass did not wait for the last
layout transition of the G-buffer it samples. Fixed here, in the render pass.

**Deferred ledger**

- A loaded material and its textures stay loaded. M16.
- Exported games probably show the fallback for every material. In the roadmap's
  ledger.
- `MeshRenderer::material_index` is unused, but the component, the scene
  format, prefabs, `greybox_gen` and the roundtrip tests still carry it
  (`material_index: 0` in every `.scene` and `.prefab`). M18.2, which
  describes components by a schema, drops it; the scene format reads the old
  key with `#[serde(default)]` so old files still load.

### M14.5 GPU culling and indirect draws
**Status:** ✅ **Complete** (2026-12-26), in [#71](https://github.com/nstoilov99/crusty-engine/pull/71).

**Goal:** the number of draw calls does not depend on the scene.

**What changed**

- **The GPU decides what is drawn.** The main thread puts every instance into
  one list, without culling or sorting. Compute passes test each against the
  camera and the shadow box and write the draws.
- **One call for each block of geometry and view.** `bench_10k` and `bench_100k`
  each take one in the geometry pass and one in the shadow pass, where M14.4 took
  50 and M14.1 about 1,000.
- **The shadow pass culls too.** It drew every mesh before.
- **`verify` compares the GPU with the CPU's test** for both views in every
  captured frame. No instance differs in any scenario.
- **`smoke` checks synchronisation,** which found the two faults below.

**On the RTX 5080** (p50 in ms, `bench_10k`, against `pre-m14` in the same session)

| | Before M14 | M14.4 | M14.5 |
|---|---|---|---|
| Main thread (`cpu_ms`) | 6.67, 6.68 | 5.78, 5.76 | 0.98, 1.02 |
| Recording (`record_ms`) | 3.96, 3.98 | 0.338, 0.339 | 0.208, 0.214 |
| GPU, whole frame | 0.241, 0.240 | 0.187, 0.187 | 0.178, 0.179 |
| GPU geometry | 0.080, 0.080 | 0.060, 0.060 | 0.059, 0.059 |
| GPU shadow | 0.033, 0.033 | 0.043, 0.043 | 0.017, 0.017 |
| GPU cull | none | none | 0.015, 0.015 |

**Decisions**

- **Bounds belong to the mesh, not to the instance** as the scope had it. The GPU
  turns them into the world with the instance's matrix: less for the main thread
  to compute and to send.
- **One command for each mesh, not for each instance.** 10,000 commands with one
  instance each may cost the GPU more than the draws they replace.
- **An instance's place comes from its mesh and rank,** through a bit field and
  prefix sums. Taking places with an atomic counter is shorter, but the order
  then differs between runs, and so do pictures where two surfaces have the same
  depth.
- **The instance ring waits until its frame is done** or the render thread has
  stopped. Going on after 2 s, as it did, wrote into a buffer the GPU was reading.

| Acceptance | |
|---|---|
| 1 to 16 indirect calls in each pass, no direct draw | ✅ 1 and 1 in `bench_10k` and `bench_100k` |
| The GPU's instances are the reference's; at most 0.1% differ, within 1 cm | ✅ 0 of 4,398 and 751 (`bench_10k`), 0 of 42,468 and 269 (`bench_100k`), 0 in every other frame |
| `bench_10k`: instances, triangles, fingerprint equal M14.1's | ✅ Counters |
| Images byte for byte those of M14.4 | ✅ No image was blessed again |
| Nothing in view, all in view, a caster behind the camera, equal commands in repeated runs | ✅ Tests |
| Record time at most 25% of M14.1's; the rest not above; the cull at most 0.1 ms | ✅ 5.3%; every other time lower; the cull 0.015 ms (RTX 5080) |

**Found on the way,** all older than this task and fixed in it

- **A frame was presented without waiting for it to be drawn.** vulkano sends no
  semaphore along unless told to. The validation layer had said so for every
  frame, and M14.4 noted it as unexplained.
- **New glyphs could be drawn before their upload was visible to the shader.**
  vulkano does not see that a WGSL shader reads an image. The interface's render
  passes now state the dependency.

**Counters that changed their meaning:** the shadow pass's instances and
triangles are those inside the shadow box, not all casters. The counters of what
is seen are filled in captured frames only, so `bench` no longer reports skinned
draws and instances.

**Deferred ledger**

- Instances that stay on the GPU between frames. M16.

### M14.6 Velocity and jitter
**Status:** ✅ **Complete** (2026-12-26), in [#72](https://github.com/nstoilov99/crusty-engine/pull/72). It closes M14.

**Goal:** the frame has what temporal anti-aliasing needs, and nothing visible
changes.

**What changed**

- **The geometry pass writes a velocity target:** how far each pixel's surface
  moved on screen since the last frame, in render pixels. An instance knows its
  place in the last frame's list, and from there its last matrix and palette.
- **The projection takes a jitter,** off by default. Whatever is rebuilt from
  depth uses it; velocity does not contain it.
- **The palette and instance rings have five regions** and keep one until the
  frame after it is done as well.
- **A frame says whether there is one before it** (`has_last_frame`): not after a
  cut, a resize, other contents, another camera entity or a lost packet. A new
  instance has no last place.
- **What compared M14 with the renderer before it is gone,** as planned:
  `tests/visual/pre-m14/`, the code and test in `verify` that read it, and the two
  counters of direct draws, which can only be 0 now. The tag `pre-m14` stays.

**The whole gate, measured once more**

| Gate | |
|---|---|
| `bench_10k`: at most 16 indirect calls for the opaque geometry | ✅ 1 |
| `bench_100k`: the same | ✅ 1 |
| The GPU's culling equals the CPU's test, but for 0.1% within 1 cm | ✅ 0 instances differ in every captured frame |
| The visible geometry is the old renderer's | ✅ Same instances, triangles and fingerprint |
| GPU memory at most 3 GB | ✅ 169 MB; `bench_100k` 216 MB |
| The reference scene at 4 km | ✅ 164 pixels differ (0.008%, the limit is 0.05%) |
| Existing scenes match the images from before M14 | ✅ At most 0.01% of the pixels, and 0.066% in `reference_ssao`, where the owner allowed 0.1% |
| Record time at most 25% of the old renderer's; geometry and main thread not above; the cull at most 0.1 ms, the whole GPU time not above (M14.5) | ✅ 5.3%; geometry 0.069 against 0.080, main thread 1.0 against 6.7, whole GPU 0.19 against 0.24, the cull 0.016 (RTX 5080) |

The comparison with the old images and counters ran on the commit before the one
that deleted them.

**On the RTX 5080** (p50 in ms, `bench_10k`, against `pre-m14` in the same session)

| | Before M14 | M14.5 | M14.6 |
|---|---|---|---|
| Main thread (`cpu_ms`) | 6.67, 6.68 | 0.98, 1.02 | 1.03, 1.02 |
| Recording (`record_ms`) | 3.96, 3.98 | 0.208, 0.214 | 0.211, 0.208 |
| GPU, whole frame | 0.241, 0.240 | 0.178, 0.179 | 0.190, 0.189 |
| GPU geometry | 0.080, 0.080 | 0.059, 0.059 | 0.069, 0.069 |
| GPU shadow | 0.033, 0.033 | 0.017, 0.017 | 0.017, 0.017 |
| GPU cull | none | 0.015, 0.015 | 0.016, 0.015 |

**Small scenes got slower,** by more than the 5% (10% at p99) that `bench --check`
allows: the culling and two synchronisation steps cost a fixed amount. Recording
takes up to 0.036 ms more per frame (`bench_empty`, 25%), the whole GPU 0.011 in
the greybox scene (7%) and 0.035 in `crowd` (3%). The owner accepted that on
2026-12-27, and `benchmarks/baseline-5080.json` holds the new times, measured at
`3e12e0a`.

**Decisions**

- **The host names the shot, the renderer decides.** `Shot` holds a number that
  `GameWorld::camera_cut()` changes and the camera entity. So a scene change needs no
  message to the render thread that could be lost with a packet.
- **An instance finds its last one by entity, bones and mesh,** in a table by
  entity id, not a hash map: every instance looks, every frame.
- **The streaming fly-through may fly three times,** each in a new world, and one
  flight has to stay within the limits, which are the same. One frame in one
  flight lost its core on CI three times. The owner approved it on 2026-12-27.
- **Velocity is 0 where nothing was drawn,** also while the camera turns. Whoever
  reads the target rebuilds that motion from the camera.

**Found on the way,** older than this task and fixed in it: "Focus Selection" in
the editor took a Z-up position for a Y-up one, and a child's place for its place
in the world, so it looked beside the entity.

| Acceptance | |
|---|---|
| With jitter off, images unchanged | ✅ No image was blessed again |
| A jitter of one pixel moves the image by one pixel; velocity stays 0 | ✅ Test |
| Velocity on a moving box, a raised arm and under a moving camera, within half a pixel | ✅ Test |
| Zero after each case of "no history"; a region is not rewritten while a frame reads it as its last | ✅ Tests |

**Review:** an independent agent found one real fault: a camera cut from the
editor's interface reached the renderer a frame late. The new scenario
`editor_focus` holds the fix. The tests it found missing are written.

**Deferred ledger**

- Particles in the velocity target, and grid and debug lines over a jittered
  picture. M16, with the anti-aliasing.
- A respawn of the own player moves the camera without `GameWorld::camera_cut()`. The
  jump comes from the prediction, so the cut belongs there. M16.
- Whether the shot and the jitter belong in the packet instead of `CameraView`.
  Both are the frame's; the last frame's camera already gets this frame's jitter.
  M16, with the first reader of the history.
- One owner for "this frame follows the last one". Three places each see another
  gap today, and any of them is enough for a frame without history: the render
  thread (a frame that was not submitted), `SkinningBackend` (a missing frame
  number) and `DeferredRenderer` (another shot or size). M16.
- The limit of a velocity to what a half float holds has a test, but lavapipe
  passes it without the limit too: it rounds down by itself.

---

## M15: Clustered lights, cascaded shadows, sky and fog

### M15.1 Debug views and ambient occlusion
**Status:** ✅ **Complete** (2026-12-27), in [#78](https://github.com/nstoilov99/crusty-engine/pull/78).

**Goal:** a pass can be looked at by itself, and SSAO works at any distance.

**What changed**

- **Six debug views:** normal, albedo, material, depth, velocity and ambient
  occlusion. The keys and the palette commands existed and set a value that nothing
  read. It now travels in the packet, and `--debug-view <name>` sets it in a
  headless run.
- **SSAO counts in metres.** It compared stored depth, so its default bias occluded
  nothing beyond 1.5 m. Beside a box, the floor now has 201, 200 and 201 of 255 at
  2, 20 and 100 m, with one bias of 2.5 cm.
- **The edge of the screen:** a sample beyond it occludes nothing, and the blur no
  longer reads the opposite side.
- **The kernel turns in every pixel.** The noise gave nearly one direction on a floor and
  on some walls, which left streaks.
- **Every test that needs a device fails without one** in the local gate and in CI.

**Decisions**

- **A view is a pass of its own** in place of the composite pass. The plan said that the
  composite pass shows it. A frame without a view is the frame of before, and the passes that make the
  lit picture drop out by themselves.
- **The bias is the height above the pixel's own surface,** not a distance along the
  view as the plan said. Seen at 10° from 100 m, a floor is half a metre nearer in the
  next pixel, so a bias along the view that spares it would hide every real corner.
  Whether something hides a sample, and the range check, do go along the view.
- **One PR,** though `FramePacket` is a hot path whose changes go first: it is one field,
  and nothing could show that it works without the rest.

| Acceptance | |
|---|---|
| Each view shows the known values of a small scene | ✅ Test, to within 1.5 of 255; occlusion only as darker in the corner than on the open floor |
| With the view off, images unchanged but for `reference_ssao` | ✅ Every other image is identical |
| One bias: a box darkens the floor at 2, 20 and 100 m; a floor alone stays within 2 of 255, at 45° and 10°, and at the screen's edge | ✅ Test |
| The keys in the editor's viewport | ✅ Scenario `editor_debug_view` (7 and 0); 2 and 6 by hand. `debug_view` has the flag |

**Blessed again**

- `reference_ssao`: 66,340 pixels (3.2%) differ, by at most 14 of 255. The mannequin,
  the steps and the undersides of the ramps have other shades, the wide halo around the
  mannequin is lighter and the lines where the blocks stand are darker: from the new
  comparison, its range check and the turned kernel.
- `editor_focus`: only `gpu_memory_bytes`, by 84 KB. The scenario opens the command
  palette, which has two more rows.

**Deferred ledger**

- `ssao_intensity` is in the settings and the presets, and nothing reads it.
- A normal map that tilts the normal by 20° or more darkens a flat surface as much as a
  contact does. The old shader did too, within its 1.5 m. Done with M20.3.

### M15.2 Cascaded shadows
**Status:** ✅ **Complete** (2026-12-27), in [#81](https://github.com/nstoilov99/crusty-engine/pull/81)
and [#83](https://github.com/nstoilov99/crusty-engine/pull/83).

**Goal:** the sun casts shadows as far as one looks, and they stand still.

**What changed**

- **Four cascades** instead of one box of ±50 m: cubes around the camera, 40, 120, 360
  and 1,080 m wide, with sizes from the quality preset. Full shadow goes to 470 m in every
  direction. Each has a layer of 2,048², a view of the GPU's cull, a pass and counters.
- **Shadows stand still:** a cube moves in whole texels, also along the light, and
  turning the camera changes nothing.
- **`shadow_normal_offset`, in texels, replaces `shadow_bias`.** The old bias reached up
  to a metre, so shadows began away from the foot of what cast them.
- **Cast Shadows and Receive Shadows work.** Both were saved and could be edited, and
  the renderer read neither.
- **Characters off screen** are animated at the rate for their distance while the sun
  casts shadows. Before, all of them were at the slowest rate, and a shadow in view
  stuttered.
- **Debug view `cascades`.**

**Decisions**

- **The stability gate allows rounding,** and in the bands between two cascades 0.01
  for each texel that the inner cube moves (the owner, 2026-12-27).
- **Which cascade a point uses** follows from its place on the surface, not from the place
  off it where the shadow is looked up. Otherwise the offset moves the borders and
  full shadow ends before 470 m.
- **A cascade carries the mapping to its own box.** The shader worked it out from the
  sizes, and so did two tests.

| Acceptance | |
|---|---|
| Stability at 1,000 points, at the origin and at 4 km | ✅ At most 58 of 99,000 samples above 1/255 (495 allowed), at most 0.027 (0.05 allowed) |
| A floor alone is fully lit; a shadow starts within 3 texels of its box | ✅ Sun 5° to 90°, and 5° to 60° |
| A caster counts in the cascades that hold it, and its shadow shows | ✅ Test, also behind the camera and far towards the sun |
| One with the switch off does not cast; a surface that does not receive stays lit | ✅ Test, on the counts, the shadow and the picture |
| With the sun 5° high, a box 400 m away has a shadow | ✅ Test, in four directions |
| The GPU's culling equals the CPU's test | ✅ In all five views |
| `reference_ssao_4km` at the golden tolerance | ✅ 223 pixels differ, 1,036 allowed |
| Tier 2 on the RTX 5080: at most 1.5 ms for the four shadow passes on `bench_10k`, and 0.1 for the cull | ✅ 0.095 and 0.017 |

**Blessed again:** every scene with a sun, in #81, which explains the images. The
switches changed none.

**Deferred ledger**

- At the foot of a lit wall the floor gets about a quarter less sun, within 4 texels.
- The offset follows the normal with the normal map in it, as SSAO does (CRU-159, done with M20.3).
- Skinned meshes that cast shadows are drawn into all four cascades.

---

### M15.3 Point and spot lights
**Status:** ✅ **Complete** (2026-12-27), in [#84](https://github.com/nstoilov99/crusty-engine/pull/84)
and [#85](https://github.com/nstoilov99/crusty-engine/pull/85).

**Goal:** lights that are placed are seen, by the simplest way that is right. It is the
reference for M15.4.

**What changed**

- **`SpotLight`,** a component with an inner and an outer angle. It shines along the
  entity's forward axis. The *Add* menu, the Inspector, scenes and prefabs know it.
- **Point and spot lights light the scene.** Point lights could be placed and edited
  before, and nothing drew them.
- **Every light for every pixel,** up to 1,024: of more, the nearest to the camera, and
  the Console says so once. Hidden entities give no light.
- **Three falloffs,** all exactly zero at the radius.
- **`bench_lights`:** 768 point and 256 spot lights over the boxes of `bench_10k`, at night.
- **The rest of CRU-151:** the unused light types are gone, and the bench boxes are
  written in the game's axes. `PointLight::shadow_enabled` is out of the Inspector.

**Decisions**

- **`--bench-lights` makes the night itself** and uses the scene of `bench_10k`. A scene
  file more would change the number of assets that every image of the editor shows.
- **`InverseSquare` is `1 / (d² + 1)`,** so that a surface at the lamp is not infinitely
  bright.

| Acceptance | |
|---|---|
| A point and a spot light on a plane equal the formula on the CPU | ✅ Within 1% at every pixel but those on a hard edge, three falloffs, soft and hard cones; exactly zero outside |
| A light at 4 km looks as at the origin | ✅ The same test, at the origin and in two places far away: no pixel differs from the origin by more than 2 of 255 |
| Scenes round-trip with spot lights, and old files load | ✅ Test, in #84 |
| Images without point or spot lights unchanged | ✅ Byte for byte, all of them |
| `bench_lights` with golden and counters | ✅ 1,024 lights, 772 in view |
| A spot light placed and turned in the editor | ✅ Scenario `editor_spot_light` |

**Blessed again:** no image. The counters of every scenario have two more names and 327,760
bytes more: the buffers for the lights.

**Deferred ledger**

- These lights cast no shadows, so they shine through walls (Backlog in `ROADMAP.md`).
- They do not light particles.

---

### M15.4 Clusters
**Status:** ✅ **Complete** (2026-12-28), in [#86](https://github.com/nstoilov99/crusty-engine/pull/86).

**Goal:** the cost of a pixel depends on the lights that reach it, not on those in the scene.

**What changed**

- **The view is cut into clusters:** 16×9 tiles, and 24 slices along the depth. The first
  slice ends at 1 m, each next one is 1.35 times as deep, and the last ends at the far plane.
- **A compute pass writes which lights reach each cluster,** and a pixel goes through those
  of its own. A frame without point or spot lights has no such pass.
- **`--every-light`** draws with the loop of M15.3, to compare with.
- **Counter `max_lights_in_cluster`,** and the debug view *Lights per Cluster*.
- **Every captured frame with clusters is checked:** no pixel is in reach of a light that
  its cluster does not have.
- **`cargo xtask bench` can report passes `together`,** as the sum in each frame: the budget
  is for the clusters and the lighting as one.

**Decisions**

- **A bit for each light instead of a list of 64.** The plan was a list of indices, and the
  loop over all lights where there are more. With bits nothing is ever cut off, the order
  is that of the lights by itself, and it takes half the memory: 132 bytes for a cluster.
  The counter `clusters_over_limit` is left out: the most in any cluster says as much for
  the gate.
- **The spheres are a little larger than the lights,** by the rounding at their distance
  from the camera. The review found lights that were lost without it: 100 km away, at the
  edge of a view of 120 degrees and 136:1, and at the tip of a cone of 5 km.
- **The test is a sphere against a box** around the cluster. For a spot light it is the
  smallest sphere around its cone. That was enough: 61 lights at most in `bench_lights`.

| Acceptance | |
|---|---|
| `bench_lights` with golden and counters | ✅ The golden of M15.3 did not change |
| The same with the loop, against that image | ✅ Scenario `bench_lights_every`: identical, not only within the tolerance |
| At most 64 lights in any cluster | ✅ 61; the scenario's limit is 64 |
| Every light that a pixel of `bench_lights` gets is in its cluster | ✅ Checked in the scenario itself, on every captured frame |
| Equal to the loop: no light, camera inside a light, a light across the near plane, 65 lights in a cluster, a jitter, a size that the tiles do not divide | ✅ Test, equal to the last bit; also with 1,024 lights |
| Tier 2 on the RTX 5080: clusters and lighting at most 1.5 ms | ✅ 0.365, measured in #86; 0.351 at `db49c18c`, in `benchmarks/baseline-5080.json` |

On lavapipe the lighting pass of `bench_lights` takes 8.7 ms instead of 88 ms.

**Blessed again:** no image. The counters have one more name and about 2.3 MB more: the
clusters, for each of five ring slots.

---

### M15.5 Sky and time of day
**Status:** ✅ **Complete** (2026-12-28), in [#87](https://github.com/nstoilov99/crusty-engine/pull/87) (the light) and [#88](https://github.com/nstoilov99/crusty-engine/pull/88) (the picture).

**Goal:** a scene has a sky, and the hour decides its light.

**What changed**

- **Component `Sky`,** one for a scene: the hour, how many real minutes a day takes, how
  far the sun's path leans, air and haze. The scene's directional light stays the sun: its
  colour and intensity are what it has high on a clear day, and the hour does the rest.
- **The air is calculated,** after Hillaire 2020: what is left of the sunlight, what the
  sky sends, and from that the light on what faces up and what faces down.
- **The sky is drawn** where nothing else is, with the sun's disc, from one shader function
  that fog and reflections can read too. Below the horizon it has the horizon's colour.
- **The hour runs in Play,** and `--hour` sets it in headless and standalone runs.
- **The greybox world has a sky,** and a sun with shadows.

**Decisions**

- **The CPU makes the small tables,** not a compute shader. It needs the light of the sun
  and the sky anyway, so there is one version of that. They take about 11 ms, and only when
  the air or the haze changes. The view of the sky is made on the GPU each frame.
- **The sun fades over the last 7 degrees** above the horizon. With less, a minute of its
  day changes the light by more than 6% where there is little air.
- **The sun's disc is 20 times as bright** as a white surface in its light. Really it is
  15,000 times that, which no picture here can show; this is enough to glow.
- **The sky at night is nearly black,** as the limit of 1% of noon wants it (for the
  default sky; thin air has a darker noon). What stands under it gets a little more light,
  so that it can be seen. Moon and stars are *Unscheduled*.
- **The drawn sky has most of its rows near the horizon.** Just after sunset the edge of
  the ground's shadow is a band of a degree there, and evenly spread rows were 8% off.
- **The clock's rounding is kept,** in a resource. Without it a day as long as a real one
  would stand still at high frame rates.

| Acceptance | |
|---|---|
| Overhead at noon blue > green > red, and the horizon brighter; near the setting sun red > green > blue; at midnight below 1% of noon | ✅ Test on the CPU's sky; the drawn one is held against it on a device and is off by at most 1.3% |
| A minute of a day changes sunlight and ambient light by at most 6% of their most | ✅ Test, for 48 kinds of sky |
| The floor test of M15.2 along the sun's path | ✅ Test, with a shadow where one belongs |
| Scenes without a `Sky` are unchanged, byte for byte | ✅ No image of theirs changed |
| Playing leaves the scene unmodified | ✅ Scenario `editor_sky` |
| The greybox world at 12, 17, 19 and 21 o'clock | ✅ Scenarios `greybox`, `greybox_17h`, `greybox_19h`, `greybox_21h`, and `greybox_sunset` towards the sun |
| Tier 2 on the RTX 5080: the sky's pass at most 0.3 ms | ✅ 0.0014 |

**Blessed again:** `editor_sky`, for its sky; `greybox`, for its sky, its shadows and a sun as strong as in the other
scenes (4 instead of 1). `main_toolbar`'s menu has the new row. The counters of every
scenario have 1 MB more: the sky and its tables, for each of five ring slots.

**Left over:** an icon of its own for a Sky (CRU-162). The committed terrain of the greybox
world is in an older version of the mesh format, so `greybox_gen --check` fails; the
engine reads it.

---

### M15.6 Fog, and the whole gate
**Status:** ✅ **Complete** (2026-12-29), in [#89](https://github.com/nstoilov99/crusty-engine/pull/89) (fog),
[#90](https://github.com/nstoilov99/crusty-engine/pull/90) (names) and
[#96](https://github.com/nstoilov99/crusty-engine/pull/96) (coarse shadow meshes). It closes M15.

**Goal:** distance looks like distance, and M15 is measured.

**What changed**

- **`Sky` has fog:** how thick, up to which height, and over how many metres above it the
  fog thins out. What it takes along a ray is a formula, not steps.
- **Its colour is the sky's in that direction,** below the horizon the horizon's on that
  side, so what it hides has no outline. In front of the sky it hides only the sun's disc.
- **The greybox world has fog,** and `greybox_dusk` flies over it from noon to 19 o'clock.
  With `bench_lights` as the night, that is the demo of M15.
- **`--day-minutes`** lets the day pass in a headless run.
- **Characters have coarse meshes for the outer cascades** (`shadow_mesh.rs`). Of the
  49,000 triangles of the demo's character, the outer three draw about 14,000, 2,400 and 300.
- **Clearer names** all over the light, shadow and sky code, as the reviews asked.

**The whole gate, measured once more**

| Gate | |
|---|---|
| `bench_lights`: the picture with clusters is the one with every light for every pixel | ✅ Identical |
| At most 64 lights in any cluster | ✅ 61 |
| Shadow passes: at most 4 × the opaque pass's indirect draws | ✅ 4 against 1, checked in every scenario |
| Shadows stand still while the camera moves | ✅ 58 of 99,000 samples above 1/255 (495 allowed), at most 0.027 (0.05 allowed), beyond the 0.01 for each texel that a band between cascades moves; turning changes nothing |
| Lighting with 1,024 lights at most 1.5 ms | ✅ 0.351, the clusters included |
| Four cascades on `bench_10k` at most 1.5 ms | ✅ 0.095 |
| Sky and fog at most 0.5 ms | ✅ 0.026: the sky's passes, and what the lighting takes longer with sky and fog than without, on `greybox`. Measured at `ce5b7c18`; nothing in it changed since |
| GPU memory at most 3 GB in every scenario | ✅ At most 280 MB, in `bench_100k` |

Times are p50 in ms on the RTX 5080, at 1080p.

The old scenes there, p50 and p99 in ms, before M15 → now:

| | GPU, whole frame | Its shadow passes | Main thread | Recording |
|---|---|---|---|---|
| `locomotion` | 0.170, 0.182 → 0.207, 0.218 | 0.008, 0.009 → 0.023, 0.023 | 0.181, 0.216 → 0.195, 0.222 | 0.204, 0.233 → 0.225, 0.255 |
| `greybox` | 0.157, 0.184 → 0.279, 0.325 | none → 0.053, 0.059 | 0.161, 0.193 → 0.172, 0.202 | 0.198, 0.226 → 0.238, 0.268 |
| `crowd` | 1.279, 1.286 → 1.446, 1.453 | 0.471, 0.472 → 0.605, 0.606 | 0.373, 0.431 → 0.443, 0.504 | 0.215, 0.252 → 0.247, 0.288 |
| `reference_ssao` | 0.343, 0.375 → 0.381, 0.423 | 0.008, 0.009 → 0.023, 0.023 | 0.181, 0.216 → 0.196, 0.225 | 0.216, 0.243 → 0.239, 0.270 |
| `bench_10k` | 0.191, 0.204 → 0.289, 0.304 | 0.017, 0.018 → 0.095, 0.104 | 1.035, 1.139 → 1.149, 1.256 | 0.213, 0.246 → 0.245, 0.282 |
| `bench_100k` | 0.552, 0.656 → 1.057, 1.150 | 0.004, 0.017 → 0.493, 0.562 | 19.81, 21.08 → 21.11, 23.87 | 0.456, 0.512 → 0.499, 0.561 |
| `bench_empty` | 0.108, 0.110 → 0.113, 0.115 | 0.004, 0.004 → 0.013, 0.013 | 0.137, 0.171 → 0.141, 0.168 | 0.180, 0.212 → 0.194, 0.223 |

**They are slower,** by more than `bench --check` allows: four shadow maps with a view of
a kilometre instead of one of 100 m, the sky, and the lights. `crowd` had gone up to 2.71 ms, which the
owner did not accept; #96 brought it to 1.45. The owner accepted these times on
2026-12-29, and `benchmarks/baseline-5080.json` holds them, measured at `db49c18c`. The scene of `locomotion`,
`crowd` and `reference_ssao` got a sky and another floor in #99, in the times after the arrow only.

**`bench --check` ignores differences under 0.005 ms** since this close-out, in every pass. One build failed
against itself three times out of three, each time by up to 0.002 ms in the cull, which takes 0.015.
So a pass of 0.015 ms may get a third slower unseen. The owner approved it on 2026-12-29; the
limits of 5% and 10% stay.

| Acceptance | |
|---|---|
| Fog along a ray equals a sum of 10,000 small steps, within 1% of full fog | ✅ Test on a device: level, steep and upward, above, below and across the base |
| In full fog a wall has the colour that is there without it, within 2 of 255 | ✅ Test on a device, level and straight down |
| Density 0 leaves images unchanged | ✅ Byte for byte |

**Blessed again:** the greybox scenes, for their fog; `editor_sky`, for three rows in the
Inspector. The counters of every scenario have 20 bytes more.

**Deferred ledger**

- Particles and the grid have no fog. M16, with their other work.
- Static meshes go whole into every cascade. M16, with their level of detail.
- The filter may read as many texels past the edge of a cascade as `shadow_normal_offset`
  moves the point, 4 by default. There is no shadow there. It hardly shows, because so
  close to its edge a cascade counts at most 3%, and the next one gives the rest.

---

## M16: World

### M16.1 A packaged game that works
**Status:** ✅ **Complete** (2026-12-29), in [#116](https://github.com/nstoilov99/crusty-engine/pull/116) (every loader reads the pak) and [#117](https://github.com/nstoilov99/crusty-engine/pull/117) (the command). Closes CRU-172.

**Goal:** what runs in the editor runs from the pak.

**What was wrong:** materials, graphs, curves, animation graphs, blend spaces, clips and skeletons were read from the `content`
folder, whatever the source was. A packaged game had none of them, and did not start without `models/Duck.glb`. An export
that was started in the repository found them there and seemed to work.

**What changed**

- **Every loader that runs in the game reads through `asset_source`,** by the path below `content/`. The folder's own path is
  only given out with the feature `asset-disk`, which the game does not have, so a new loader that asks for it does not compile there. A loader that opens a path of its own still does.
- **The pak is version 3:** the scene the game starts with, a table in memory, entries read by their range through one open file, a hash for each. A path is
  found whatever its case.
- **`cargo xtask package <scene>`** makes the game without the editor, its pak and, with `--connect`, its server's address. Build Game
  in the editor does the same with the same code, `crates/cook`. It fails if a mesh of a scene's
  collision cannot be read.
- **`cargo xtask verify --packaged`** packages the game and compares it with the goldens, from an empty folder outside the
  project. It is a step of the gate, and `main` has a scenario.
- **Out of Git:** `build/export`. `cargo xtask package` replaces `scripts/export_windows.ps1` and `.sh`.

**Decisions**

- **The compiler finds a loader that asks for the content folder.** Rejected: a check at run time that a path is not opened on disk, which
  finds only what a test happens to load.
- **A headless run fails when it read a file that the pak does not have.** The fallback for a missing material can look right in
  a frame. Asking whether a file exists is allowed.
- **The package has the collision cooked anew where it is out of date,** and the content folder stays as it is. If only the
  scene's hash is another, it keeps the folder's: a client and a server need the same manifest to the byte.
- **A package is made whole in a folder of its own,** and only then replaces the older one, which is
  put back if a file cannot be moved. Files that are not a package's are never replaced.
- **`verify --packaged` packages the game as `cargo run` compiles it.** The release profile takes several times longer and proves nothing
  more about files.

| Acceptance | |
|---|---|
| `locomotion_demo`, `main` and `greybox` from the package give the goldens from disk; the first two, in which something moves, also after a second | ✅ `verify --packaged`, on Linux with lavapipe |
| The game starts without any `.fbx`, `.glb`, `.gltf` and `.obj` in the pak | ✅ `a_game_in_a_pak_draws_what_it_draws_from_the_folder` |
| `verify --packaged` fails when a run reads a path that the pak does not have | ✅ The same test takes a material out |
| A read of one entry reads its bytes and nothing else; a cut-off or altered pak is an error | ✅ Tests of `pak.rs`, with every byte that means something changed, and every length cut |
| A packaged game in a window, by hand | **Not run** |

**Deferred ledger**

- **Particles are drawn in the order that the GPU's threads made them,** so `main` has a tolerance (the follow-up ledger has it).
- **The pak holds everything in `content/`,** sources too. Until M16.3.
- **Claw scripts are read from disk.** M21.
- **Two scenes with the same file name share their collision** (CRU-145), so they cannot both be packed. M16.3.

### M16.2 Sources in the project, imports in a cache
**Status:** ✅ **Complete** (2026-12-29), in [#119](https://github.com/nstoilov99/crusty-engine/pull/119) (the cache), [#121](https://github.com/nstoilov99/crusty-engine/pull/121) (the import) and [#123](https://github.com/nstoilov99/crusty-engine/pull/123) (sources that change). Closes CRU-200 and CRU-175.

**Goal:** a model's source is the asset; what an import makes of it can be deleted at any time.

**What changed**

- **A scene names `models/Duck.glb` and a graph names `Defeated.fbx#Defeated`.** What is made of them is in `.cache/import/`,
  outside Git. Importing copies the source into `content/`.
- **`crates/rules`** runs a rule again only when a file that it read, or its version, is another. It needs no engine. The import is the first rule.
- **`<source>.import`** has the settings, the material slots, and the names and markers of the clips. `.mesh.ron` is gone.
- **The pak has the imports and no source,** and the game no reader for FBX, glTF or OBJ.
- **The editor follows the files:** a source, its `.import` file or a file that it names is saved, and the scene, the
  animations and the previews show it. Before, only the Duck did. A sound that was saved is read again too. The menu of a source has Reimport and Show Source File.
- **Found on the way:** every part of an FBX got the first material of the file, and the tests of the FBX reader had
  skipped themselves for want of their file.

**Decisions**

- **The material slots stay out of the cooked mesh,** against ADR 0005: another material would have made the collision out of date.
- **A clip is found by its name in the source, then by its length and keys,** before the import settings are applied, so that
  another scale does not make it another clip.
- **What was made is compared, not what was read.** An import that gives the same bytes changes nothing in the editor.
- **A source that breaks stays on the screen as it was,** and the Console has the reason. It is read again when a file changes.

| Acceptance | |
|---|---|
| Deleting the cache changes nothing but the time of the next start | ✅ `cargo xtask verify` from an empty `.cache/`; CI always starts without one |
| Models that collide import to the same bytes on Linux and Windows | ✅ `the_meshes_are_the_same_bytes_on_every_system`, in CI on both |
| Markers, slots and clip names survive a deleted cache, a reimport and a changed source | ✅ Tests of `assets/import`, with the clips in another order too |
| The game has neither `crates/rules` nor a reader for models | ✅ `scripts/lint_client_deps.sh`, in the gate and in CI |
| The scene shows a source as it is now | ✅ `game_client/tests/imports.rs`; the file watcher by hand, in a window on Linux |

**Deferred ledger**

- **A file that is put into `content/` while the editor runs** is in the asset browser after the next change that is made there, as before.
- **A tab that is open while its file is renamed saves to the old name** (CRU-222).
- **A source that is saved in the first moments of the editor,** or a file that it names, can be read by the scene before the
  save and by the first look after it. The editor then sees no change; Reimport shows it.
- **That a sound is heard anew after it was saved** was not tried: the server has no sound device.

### M16.3 The cook
**Status:** ✅ **Complete** (2026-12-30), in [#127](https://github.com/nstoilov99/crusty-engine/pull/127) (one hash for collision), [#129](https://github.com/nstoilov99/crusty-engine/pull/129) (collision as a rule), [#137](https://github.com/nstoilov99/crusty-engine/pull/137) (binary content) and [#138](https://github.com/nstoilov99/crusty-engine/pull/138) (what a package has in it). Closes CRU-201, CRU-145, CRU-173 and CRU-174.

**Goal:** the package has what the game uses, in the form the game reads fastest, and a small change costs little.

**What changed**

- **`crates/cook` makes all of it,** as rules with their results in `.cache/cook/`: the collision of a scene, a texture (a copy until M16.5) and
  the pak. `cargo xtask cook`, the package and the editor use the same ones. `tools/collision_cooker` is gone.
- **Nobody has to cook a scene any more.** Opening it does, in the editor and in the game that runs from the project. The collision of
  `demo` and `main` left Git; that of `greybox`, which the servers are filled from, stays.
- **A scene's collision is named by its whole path,** so two scenes with the same file name can both be packed.
- **Client and server compare one collision hash,** made of the places and hashes of the cells. A client without the collision does not join.
- **Content is MessagePack in the pak,** with a header for kind and version (`crates/content_format`). In the project it stays RON.
- **The pak has what its scenes name, and what that names in turn.** `always_packed` in `project.ron` lists what only code names.
  `cargo xtask cook --explain` says why each file is in, and what is not.

**Decisions**

- **Any text that is the path of a content file counts as a name of it.** Rejected: that each component and node says which of its
  fields are paths. One that forgot to would be missing in the package and nowhere else; this way a file too many can get in.
- **The binary form is not kept in the cache.** Making it takes a few milliseconds, and it depends on the defaults of the structs, which no
  version of a rule would tell.
- **The pak is made in memory** and kept in the cache too. The big world (M16.9) may need a rule for each part of it.
- **Scenes and prefabs are packed as the tree of their text,** which the descriptions of the components read since M18.2, not through serde's types as planned.
- **The writer of the pak stays beside its reader in the engine,** against the plan: they share the layout, and tests of the engine use it.

| Acceptance | |
|---|---|
| Every component and every content file is the same after RON → binary → value | ✅ `engine/tests/component_files.rs`, `crates/cook/src/binary.rs` |
| The pak of `main` has no source and no RON | ✅ `crates/cook/tests/content.rs`; `cargo xtask verify --packaged` |
| A touched texture runs its rule and the pak's; a second cook none, in at most 2 s | ✅ The same test; 0.2 s on the server |
| Two cooks from nothing give the same pak | ✅ The same test |
| Each scene has the collision hash that is written down, on Linux and Windows | ✅ `crates/cook/tests/collision.rs`, in CI on both |
| A cook that is killed leaves nothing that is trusted wrongly | ✅ Tests of `crates/rules`: the record is written last and every output is checked against its hash |
| A packaged Windows client joins a Linux server | **Not run**, waits for the owner's PC |

**Deferred ledger**

- **A server that was filled before M16.3 has to be filled again:** `cargo xtask host`, or `fill-collision`.
- **What this engine does not know in a scene is packed and does nothing.** That the package leaves it out and says so (ADR 0008, decision 5) goes with M18.4.
- **A graph or curve that cannot be read is reported without the reason** (CRU-228).
- **`--bench-world` puts the names of its materials together,** so a package that is to be measured with it needs `scenes/bench/` in the list.
- **`always_packed` has no field in Project Settings.** It is edited in `project.ron`, and the editor keeps it.
- **A scene that names a file which is not there is packed without it;** only collision with a hole stops the package. M18.4 has the check of links.

### M16.4 One file for input
**Status:** ✅ **Complete** (2026-12-30), in [#142](https://github.com/nstoilov99/crusty-engine/pull/142). Closes CRU-202, CRU-77, CRU-167 and CRU-190.

**Goal:** what a key does is written in one place.

**What changed**

- **`content/input/default.input` holds the actions and the mapping contexts,** and a package always has it. The defaults in code,
  `config/input_actions.ron` and the `.inputaction` and `.mappingcontext` files are gone, and with them the older input system beside Enhanced Input.
- **Project Settings ▸ Input edits it,** and a double-click on the file opens that page. New there: Rename for actions and contexts, a name asked for at
  the start, modifiers for every binding, and **Listen**, which takes the next key, mouse button or gamepad input.
- **A saved key works at once,** also when another program saved the file. What is held then is not pressed anew.
- **Multiplayer uses the same actions.** It read its own keys before. The actions `next_target` and `ability_1` to `ability_4` are new, and the
  gamepad moves the player there too. They are read before multiplayer's step and the schedule, so none is a frame late.
- **A file with a mistake is told with its line** and is not saved over: the page shows the mistake instead of the rows (CRU-167).
  Nor is one that another program changed while the page had edits, until you choose which one to keep.
- **"Reveal in Explorer" has the name that the system uses,** in the menu and in the command palette (CRU-77).

**Decisions**

- **No defaults in code.** Without the file the game starts, says so and has no keys. Rejected: a copy in code to fall back to, which is a second
  place that says what a key does. "Reset to Defaults" went with it; Git has the old file.
- **No triggers for a single binding.** The file had a place for them and nothing evaluated them. Those of an action stay.
- **A name that is misspelled or there twice is a mistake,** as the next save would drop it.
- **An action's name is its key in the file** and is not written a second time inside it.
- **The trial action "Shoot" was not taken over.** Nothing at run time read it.

| Acceptance | |
|---|---|
| The packaged game moves and jumps with the keys of that file | ✅ `cargo xtask verify --packaged`, scenario `locomotion_walk` |
| A key changed in Project Settings works in Play without a restart | ✅ `game_client/tests/unsaved.rs`, `what_is_pressed_is_bound_and_works_in_play` |
| A player on a server has the keys of the file | ✅ `game_client/src/net.rs`, by a test; not tried on a server with a changed key |
| Every action of before is in the file | ✅ `engine/src/engine/input/input_file.rs`, `the_projects_file_has_every_action_with_an_input` |

**Deferred ledger**

- **An own `config/input_actions.ron` is not read any more.** It has nearly the same form: save it as
  `content/input/default.input`, take the `name` lines out of its actions and the `triggers` out of its bindings, and add the actions for multiplayer. Nor is `config/input_bindings.ron`, the form before it.
- **The triggers of an action do not hold back the game yet:** jump, multiplayer and a graph's `event_input_action` ask whether it is pressed, not
  whether its Held or Tap has fired (CRU-237, M19).
- **Keys that a player changes** go to a file in the user's folder, with the screen that changes them.
- **A rename does not reach the graphs,** which find an action by its name; nor does one of `global` or `gameplay` reach the game.
- **Listen was not tried with a real gamepad:** the server has none.

### M16.5 Textures
**Status:** ✅ **Complete** (2026-12-30), in [#144](https://github.com/nstoilov99/crusty-engine/pull/144) (cooked textures) and [#147](https://github.com/nstoilov99/crusty-engine/pull/147) (what nothing uses leaves). Closes CRU-203, CRU-133 and CRU-134.

**Goal:** textures that are sharp far away, take a third of the memory, and leave when nobody uses them.

**What changed**

- **A rule cooks every texture** with all its smaller sizes to compressed blocks: BC7 for colour, BC5 for normals, BC7 or BC4 for other data.
  The editor, the game that runs from the project and the package use the same results, in `.cache/import`.
- **What a texture holds follows from the slot of the material.** Normal, roughness and occlusion maps were read as colours before (CRU-133).
- **The editor shows a picture at once** and the cooked one when it is ready. Nothing waits for the GPU any more.
- **A material that nothing names leaves after 600 frames, and its textures with it** (CRU-134). Those that came after it move up in the table.
- **What cannot be read is magenta.** It was white, as a mesh without a material is.
- **A card without BC textures or anisotropic filtering is refused,** with a message that names what is missing.

**Decisions**

- **No setting for what a texture holds,** against the plan, which had one in the `.import` file. Only materials load textures, so it could only contradict the slot.
- **`texture-compressor` makes the blocks.** It is pure Rust and gives the same bytes on every system; as it is young and has one author, its version is pinned
  and a test has the hashes of its results. Rejected: `dds`, a little worse and slower on our pictures, with more dependencies.
- **600 frames instead of at once,** so that a spell that is cast now and then does not read its files each time. If the textures do not all fit, at once.
- **An index is published with its table.** It was fixed for good before; now one that is free can go to another material, and a table that could not be made still fits.

| Acceptance | |
|---|---|
| At least 38 dB for colour, and normals within 2° on average | ✅ Tests of `assets/texture/cook.rs` |
| A normal map lights a sphere as the formula says; as sRGB it fails | ✅ `a_normal_map_is_lit_as_the_formula_says`: the normals of a sphere on a flat floor, also with the texture turned |
| 100 changes between two scenes leave GPU memory as after the first | ✅ Test of `material.rs`, on the materials and textures alone |
| Every golden with a texture changes, once, in one PR | ✅ #144 |
| Touching one texture runs its rule and the pak's, and no other | ✅ `crates/cook/tests/content.rs` |

**Deferred ledger**

- **An imported mesh still had an uncompressed copy of its pictures in it,** which only the import read. ✅ Done with CRU-240.
- **Meshes stay until the program ends,** but for those of streamed cells.
- **A picture that is changed while the game runs from the project** is read anew in the editor only, as before.
- **In the editor, what a graph spawns can miss its material for one frame** if that was not loaded: materials are looked up before the graphs run, as before.

### M16.6 Precision to 16 km
**Status:** ✅ **Complete** (2026-12-30), in [#150](https://github.com/nstoilov99/crusty-engine/pull/150). Closes CRU-204.

**Goal:** nothing shakes, however far from the origin it is.

**What changed**

- **The camera has a direction instead of a target,** in the game and in the editor, and no view matrix has a position in it.
- **Particles, grid, debug lines, the gizmo and the planes of the cull are relative to the camera.** Particles are simulated relative to
  their emitter, and those in the air stay where they are when it moves.
- **Particles take the fog,** and with the new switch `Lit` the colour of the sun and the sky. Smoke and dust have it on when they are made from the preset.
- **The editor's camera has its place in `f64`,** so a slow orbit or pan does not wait and jump.
- **`--offset` moves streamed worlds, camera paths and the editor's scene, too.**

**Decisions**

- **`Lit` is off unless it is set,** so that the effects in existing scenes look as before. Fire shines by itself.
- **The largest offset that is compared is a whole number of the shadow's texels,** 16,002 m by 16,000 m: the scene's sun falls along (0.6, 0, -0.8) for that.
- **The editor's pan is faster by an eighth at the start,** as the camera now knows its true distance to the origin: 11.2 m and not 10.

| Acceptance | |
|---|---|
| `reference_16km` is the shot at the origin | ✅ No pixel differs by more than 1 of 255 |
| It fails without particles, without lines, and when the slow particle stands still | ✅ `far_from_origin.rs`: 2,480 to 2,847 pixels differ, and 460 may |
| Turning by 0.01° at 16 km moves a point as at the origin, within 0.05 pixels | ✅ `a_small_turn_moves_the_picture_the_same_16_km_away` |

**Deferred ledger**

- **The cooked collision stays where it is** with `--offset`: characters have no ground there.
- **A scene that `--offset` moved cannot be saved,** or its objects would stay there.
- **The gizmo of a child is drawn where the child would be without its parent,** at the origin too, as before: CRU-241.
- **Positions in scenes and in the physics are still `f32`,** which is out of scope: an object 16 km away stands on whole millimetres.

---

### M16.7 Heights in the shared collision
**Status:** ✅ **Complete** (2026-12-30), in [#156](https://github.com/nstoilov99/crusty-engine/pull/156). Closes CRU-205.

**Goal:** client and server walk on heights, and nobody can tell.

**What changed**

- **A cell's collision may have heights, triangles or both.** Heights are section 2 of `.ccol`, 33 × 33 of them 2 m apart, and make it version 2. A cell without them is
  written as version 1, byte for byte as before, so no committed collision changes.
- **The store finds the triangles of the ground by their place in the grid,** without a tree, and gives them to the same casts.
- **`LoadedChunk::read` builds a cell without a store,** so another thread can do it, and `ChunkStore::insert` puts it in.
- **`ChunkStore::memory_bytes`** says what the store takes.

**Decisions**

- **The id of a triangle of the ground** (`heights::ground_id`) is two zero bits, 16 bits each for the cell's X and Y, and 30 for the square and its half. So the ground wins a tie
  once M16.8 marks the other kinds. Cells beyond 32,768 from the origin, 2,097 km, are refused.
- **A ray asks the cells on both sides of a border that it touches,** and is cast in `f64`. Until now both had the triangles of the border, which hid that a
  ray rounded into the coordinates of a cell can pass between two.
- **The corners of a triangle are in the order of `greybox_gen`'s mesh,** because the last bits of a cast depend on it.

| Acceptance | |
|---|---|
| 10,000 rays, sweeps and contacts give the same on heights as on a mesh, to the last bit | ✅ `heights_answer_as_a_mesh_does`: also on edges and corners, beside props, and with cells loaded in another order |
| A reader of version 1 refuses the new file | ✅ The file says version 2, and that reader takes only 1: `a_cell_has_heights_triangles_or_both`. The old reader itself was tried, too |
| 64 cells of heights take at most a tenth of the same as triangles | ✅ A fiftieth: 0.33 MB and 16.8 MB |

Queries take about as long as before (a ray 5% longer, for `f64`). A cell of ground is read and built in 1 µs instead of 98.

**Deferred ledger**

- **Nothing makes heights yet,** and the two highest bits of an id say nothing about props and entities until M16.8.

### M16.8 Terrain
**Status:** ✅ **Complete** (2026-12-30), in [#157](https://github.com/nstoilov99/crusty-engine/pull/157) (darker ground, triangles the right way round) and [#158](https://github.com/nstoilov99/crusty-engine/pull/158) (the heights). Closes CRU-206, CRU-150 and CRU-170.

**Goal:** the ground is a heightfield: small to store, one truth for picture and collision, ready for brushes.

**What changed**

- **A sector of 4 × 4 cells is one file of 129 × 129 heights** with a version and one material (`game_shared::terrain`). The world manifest, now version 2, lists them,
  and a cell has no mesh in it any more.
- **The cook copies a cell's heights into its collision** and refuses a world in which two sectors disagree along their edge.
- **The client reads all heights of a world when it starts** and makes a cell's mesh on the streamer's thread when the cell loads. A cell's entity stands at the corner of its cell.
- **`greybox_gen` writes 4 files of heights instead of 64 meshes.** They take 0.3 MB instead of 4.9, and the collision in Git 0.3 MB instead of 4.3.
- **The ids of entities' triangles start with the bits 10,** so the ground wins every tie.

**Decisions**

- **One rule for the scene and not one for each cell.** Making a cell's collision is a copy of 4 KB. A record of its own for each would cost more than that, and 16,384 of them on
  a disk far more. So the rule makes all cells and the cache writes those that came out as others, which are the cells that have the changed height.
- **The files are binary in the project, too.** They are like pictures: nobody edits them as text.
- **Greybox's collision in Git is still written as a whole** when any of it changed, 64 small files. The rule's cache writes only the changed cells.

| Acceptance | |
|---|---|
| The parity suite, native and in WASM on a live server, with the ten traces as they are | ✅ No trace was recorded again. `wasm_parity_traces_match_native` and the other 22 live tests, and `cargo xtask collision-check` |
| A new trace crosses a cell's and a sector's edge on a slope | ✅ `sector_edge`: down over both and back |
| `uniform-250` holds the M13 bars; server memory and `move_tick` before and after | ✅ One run of 10 minutes with every bar held: `move_tick` p95 5.39 ms (bar: 35), 20 ticks each second. Before and after are in the table below |
| One changed height cooks only the cells that read it, with the same bytes on Linux and Windows | ✅ `a_changed_height_cooks_only_the_cells_that_have_it`: in the middle, beside an edge, on one, on a corner, all between sectors too, with two hashes for both systems |
| No image of Greybox changes with the heights | ✅ All of them the same to the last bit, also at the edge of the world. The editor's pictures count 79 assets instead of 143, and have 4 MB fewer on the GPU |

| `uniform-250` | Before | After |
|---|---|---|
| Measured for | 3 minutes | 10 minutes |
| `move_tick`, p95 | 5.88 ms | 5.39 ms |
| `move_tick`, longest | 6.67 ms | 6.94 ms |
| Round trip, p95 | 10.4 ms | 8.9 ms |
| Server memory | 445 to 477 MiB | 435 to 512 MiB |
| Cells of collision | 81 | 64 |

**Deferred ledger**

- **The editor could not change a height** until M18.9. A changed file is read when the scene is opened again.
- **The manifest still lists every cell** and is walked when a world loads; M16.9 finds them by their place.
- **For M16.9 to measure,** with 1,024 sectors (68 MiB): one changed height reads all sectors, gathers the triangles of all entities and hashes every cell again, and the
  editor reads the whole world on its main thread after each cook.

### M16.9 A world of 16,384 cells, and its measures
**Status:** ✅ **Complete** (2026-12-30), in [#172](https://github.com/nstoilov99/crusty-engine/pull/172) (cells by their place), [#173](https://github.com/nstoilov99/crusty-engine/pull/173) (the world), [#174](https://github.com/nstoilov99/crusty-engine/pull/174) (the flight without a window) and [#175](https://github.com/nstoilov99/crusty-engine/pull/175) (the flight in a window). Closes CRU-207.

**Goal:** the large world exists, and every number of the gate can be read before anything is made faster.

**What changed**

- **The streamer asks for the 25 cells around the camera by their places.** Until now it built two sets of all cells in every frame.
- **`cargo xtask big-world` makes the world of the gate** from a seed: 8 × 8 km of hills and ridges, eight materials with textures, sixteen meshes of rocks, and where 1.3 million of them stand.
- **The camera's path over it is one function** (`world::flight`), and `world::detail` says what of the cells around the camera a frame does not have.
- **`cargo xtask fly --headless` holds all 535 frames of the path to the gate**, and `cargo xtask fly` flies it by the clock. Both name each missing part with its cell and its frames.
- **A headless flight checks the cull of every frame,** and `--timings` has the highest GPU and process memory.
- **A click in the editor finds the ground of a streamed world again.** Since M16.8 its mesh has no file, and the click looked for one.
- **The camera of the big world's scene sees 12 km far.** The other scenes stay as they are.

**Decisions**

- **The manifest is text in the project and binary in the pak.** The search for the files that a package needs reads text only.
- **All limits of the flight without a window are switched on at once,** for the ground alone holds them. M16.10 and M16.12 have to keep them.
- **Every frame says where its camera was,** so a flight that stands still is not taken for a good one.
- **A flight in a window counts only as a whole:** in 1920 × 1080 pixels, whatever the scale of the desktop, with every frame that was sent handed to the screen and no gap of more than a second from the start to the
  end. A window that is closed, minimised or resized is an error.
- **The count takes levels that keep the corners which stand out most.** With them the path holds the gate. With levels that leave out every second line it comes to 1.9 million triangles for the
  camera and 4.2 million for the cascades, so M16.11 has to make the better ones.
- **A part of a cell can be held back on purpose** only in a run without a window (`--late`), where the same frames lack it each time.

| Acceptance | |
|---|---|
| The big world in at most 5 minutes, after a change to one height at most 5 s, the small one at most 20 s | ✅ 2.5 s with its pak of 143.5 MB, 1.5 s, 1.2 s |
| `update_streaming` visits as many cells in 1,024 as in 16,384 | ✅ 50 in both: `a_frame_looks_at_as_many_cells_in_a_large_world_as_in_a_small_one` |
| `fly` names the right cells and frames when a mesh, a texture or a collision is late, and when one fails to load | ✅ Tried with each kind, one at a time, and with damaged files in a copy of the pak |
| `fly --headless` fails for one frame over a limit, a missing view, swapped geometry blocks, a flight cut short | ✅ `a_flight_is_held_to_the_gate_in_every_frame`, and on a device `two_blocks_that_are_bound_the_wrong_way_around_are_noticed` |
| A flight without a window in at most 10 minutes | ✅ 2.5 minutes |

| The flight without a window | Most in any frame | Limit |
|---|---|---|
| Calls | 5 | 64 |
| Triangles | 217,088 | 3 million |
| GPU memory | 224 MB | 3 GB |
| Process memory | 417 MB | 6 GB |

| The count, with props and levels | Most on the path | Limit |
|---|---|---|
| Triangles for the camera | 0.94 million | 1.2 million |
| Triangles for the cascades | 0.96 million | 1.3 million |
| Geometry blocks, times five views | 40 | 45 |

**The flight in a window** was flown on the agent machine, on a software renderer at 9 frames each second: all 133 seconds, with cells missing in 1,045 of 1,161 frames, first the
collision and at times the ground. That is not the gate's number, which counts on the owner's PC, but it shows two things that M16.10 has to change:

- **The streamer gets about one piece each frame,** because it asks for two at a time and the answer is there in the next one. The path needs 26 every 1.5 s, half of them collision, which comes last.
- **The first cell with a new material reads its textures on the main thread:** 157 ms in one frame, where the gate allows 2. All other frames took 1.2 ms at most, 0.29 ms at p99. Once all
  sectors are always loaded, so are all materials of the ground; those of the props (M16.12) are not.

**Deferred ledger**

- **The flight in a window on the owner's PC** was left open. ✅ Done in [M16.16](#m1616-the-whole-gate).
- **The heights of the whole world are read when it starts,** 68 MiB. That stays, for all sectors are drawn from M16.10 on.

### M16.10 Sectors to the horizon
**Status:** ✅ **Complete** (2026-12-30), in [#177](https://github.com/nstoilov99/crusty-engine/pull/177) (levels and skirts), [#178](https://github.com/nstoilov99/crusty-engine/pull/178) (several threads), [#179](https://github.com/nstoilov99/crusty-engine/pull/179) (sectors) and [#180](https://github.com/nstoilov99/crusty-engine/pull/180) (the editor). Closes CRU-208.

**Goal:** flying over 8 km costs the same per frame as standing in 512 m.

**What changed**

- **The ground reaches to the end of the world.** Each sector of 4 × 4 cells has a mesh with heights 8 m apart, made when the world loads. Near the camera its cells take
  its place in one frame, once all 16 are there. So a cell that is late or fails is coarse, and never a hole.
- **Cells and sectors have three coarser levels,** each with its measured distance from the real heights. The coarsest that is off by at most half a pixel is drawn, or one texel in a shadow cascade.
- **Skirts close the edges** between levels, and between a sector and the cells beside it.
- **One to four threads make the cells and read collision.** Before, one thread had two requests at a time. Collision goes first, also when it is ready.
- **Both flights look for holes in every frame,** in the whole world, and for ground that is drawn twice. `--slow` lets everything come late.
- **The editor has no mode for the whole world any more,** since the ground is always all there. Cells and collision load around its camera, as in the game.

**Decisions**

- **Half a pixel for the ground,** where the plan had one: with one, a picture of the big world was over the level tolerance. So the world's definition
  is tighter, too: sectors at most 0.27 m off, which the big world holds.
- **In the corners of the picture it is up to 0.8 of a pixel** where a sector shows its own mesh. Near is a matter of distance alone, so that a camera that turns asks for nothing.
- **The streamer despawns one kind of ground and spawns the other,** instead of hiding it: nothing else has to know that there are two.
- **A skirt leans outwards.** One that hangs straight down has no width when seen from right above, and the test on a device showed the background there.
- **Play does not wait for the collision around its start,** against the plan: nothing in the game stands on the streamed collision but the debug drawing. Prediction has its own.
- **An object that is dropped on ground far away stands on the full heights,** which are not the ones that are drawn there, or it would float when the camera comes near.
- **A flight in a window fails now for its streaming times,** 2 ms in the worst frame and 1 ms at p99. Before, it only said them.

| Acceptance | |
|---|---|
| The headless flight holds the limits for memory, and at most 45 calls | ✅ The table below |
| The flight in real time has no missing cell and holds the streaming times | ✅ On the owner's PC in [M16.16](#m1616-the-whole-gate). Before, on the agent machine's software renderer, at 2 frames each second: no hole; collision missing in 2 of 290 frames, where one frame had taken more than a second; streaming 0.57 ms at p99, with one frame of 2.81 |
| No background along edges and corners, with levels forced | ✅ `no_background_shows_between_two_levels`: 1,000 seeded cameras on a device, with random levels, cells and sectors. That each sector is covered once while they load and leave: `streaming_acceptance.rs`, after every update |
| The picture stays within the level tolerance, also under a low sun | ✅ Four scenarios against ground with every height, on smooth and rough ground, at noon and in the evening: at most 1,042 of 518,400 pixels differ, 2,592 may |
| Everything 200 ms late, and no hole | ✅ `cargo xtask fly --headless --slow 1`, 250 ms: at most 20 sectors waited for their cells, in 84 of 535 frames, and none had a hole |
| 100 flights in and out leave memory and entities as after the first | ✅ `a_world_that_unloads_gives_its_gpu_memory_back`, to the byte |

| The flight without a window | Most in any frame | Limit |
|---|---|---|
| Calls | 35 | 45 |
| Triangles | 459,392 | 3 million |
| GPU memory | 587 MB | 3 GB |
| Process memory | 945 MB | 6 GB |

**Deferred ledger**

- **The flight in a window on the owner's PC** was left open. ✅ Done in [M16.16](#m1616-the-whole-gate).
- **What a level does to the light is not measured,** only how far it is off. M16.11 has the same question for the props.
- **All sectors are made in one frame,** the first of a world, on all cores. A loading screen is M19's.
- **A cook of the big world is still checked cell by cell,** and the editor reads the whole world again after it (M16.8's ledger).

### M16.11 Levels of detail
**Status:** ✅ **Complete** (2026-12-31), in [#181](https://github.com/nstoilov99/crusty-engine/pull/181) (the levels) and [#182](https://github.com/nstoilov99/crusty-engine/pull/182) (the choice and the pictures). Closes CRU-209.

**Goal:** what is far away costs little and looks the same.

**What changed**

- **Every mesh that does not bend has up to three coarser levels,** each with about a quarter of the triangles of the one before, and its measured error. An import and the cook write them into the `.mesh`.
- **Each instance has a level of its own in the camera and in each cascade,** where before all instances of a mesh had the one of the largest. The GPU chooses it, and the CPU checks the choice.
- **What is under two pixels is not drawn,** nor into a cascade what is under four of its texels.
- **`verify` compiles the engine once less:** the program that makes the big world was built with features of its own. On Windows in CI that took 3.5 minutes.
- **`--level` forces a level,** and pictures with and without levels are compared.

**Decisions**

- **Our own simplifier, and no library:** corners go into their neighbours, the cheapest first, by the largest distance that comes of it. Summed quadrics, the usual way, were off by twice as much and missed the budget:
  1.43 million triangles for the camera and 1.78 million for the cascades.
- **A level of at most 16 triangles keeps no seams of the texture,** against the plan. They leave no room for them; with them the count was 1.24 million. It is for what is about 8 pixels wide.
- **A cascade never draws a finer level than the camera,** as far as it reaches. The pictures showed why: the whole mesh shadowed the coarser one that the camera drew, as a dark dent on a ball.
- **Shadows keep one texel.** Two thirds looked the same and came to 1.76 million triangles.

| Acceptance | |
|---|---|
| The count over the big world: at most 1.2 million triangles for the camera and 1.3 million for the cascades | ✅ 1,112,720 and 1,195,288, with the levels and the choice of the engine: `the_path_over_the_big_world_can_hold_the_gate` |
| A ball of 7 m and 1,000 triangles draws at most 50 from 1 km | ❌ **62,** which the owner accepted (2026-12-31), and 14 from about 1.35 km. A level between the two breaks the cascades' budget, and 14 triangles cannot be nearer to a ball |
| With levels against without, within the level tolerance | ✅ Nine scenarios: `bench_10k`, `greybox`, the sixteen rocks from 3 m to 1.6 km, the big and the rough world at noon and in the evening, and the frames around the switch of four sectors. At most 0.28% of the pixels differ, 0.5% may |
| No background along the ground's edges, with the levels that the cull chooses | ✅ `no_background_shows_between_two_levels`, every fourth of its 1,000 cameras |
| The commands equal the CPU's choice in every scenario, also with one mesh at three sizes | ✅ `verify`, 0 instances differ; `a_view_draws_the_coarsest_level_that_is_right_enough` |
| `bench_100k` draws at most 3 million triangles over all views | ✅ 0.56 million, 4.1 before |
| `crowd` passes `bench --check` | ❌ Measured in [M16.16](#m1616-the-whole-gate), with M16.14 in it: 1.726 ms instead of 1.446. The owner accepted it |

**Deferred ledger**

- **The benchmark on the owner's PC** was left open. ✅ Done in [M16.16](#m1616-the-whole-gate).
- **A crowd gets thinner at the horizon,** where its members are under two pixels. `bench_100k` shows 24,900 of 42,500 boxes, and 1.3% of its pixels are other ones. One pixel instead of two would be 2.1 million triangles over the big world.
- **Rocks far away have a slightly darker rim** than whole ones, a pixel wide, within the tolerance.
- **Levels take time to make:** 0.13 s for 1,000 triangles, 1 s for 10,000, 8 s for 100,000, on one thread, once for each import. A `.mesh` file from before has none, and they are made each time it loads. After this update every model is imported once more; those that the first scene names, before it shows.

### M16.12 Props and foliage
**Status:** ✅ **Complete** (2026-12-31), in [#191](https://github.com/nstoilov99/crusty-engine/pull/191) (the lists and their collision), [#192](https://github.com/nstoilov99/crusty-engine/pull/192) (the GPU) and [#193](https://github.com/nstoilov99/crusty-engine/pull/193) (streaming, pictures and the bench). Closes CRU-210.

**Goal:** a cell can have thousands of things in it without an entity for each.

**What changed**

- **A prop is 28 bytes in a list** and no entity: a mesh, a material, a place, a size and a turn. The world has one list of the large ones, which is always there, and each sector one of its small ones, which shows while the camera is near.
- **A list is uploaded once.** All of a world have a fixed place in one buffer, so one that comes or goes moves no other, and one that comes back costs nothing. The cull goes through them in groups of 64, then one by one, with a level for each view.
- **A kind of prop may name a small mesh for its collision.** The cook puts it into the cells that the prop reaches into, so client and server need nothing new for it.
- **The big world has its 1.3 million rocks and stones,** and `fly` names a cell whose props, or their textures, are not there.
- **`bench` has two scenes of the big world,** with and without the props. They time 460 m of the flight, without the checks of `fly` (`--unchecked`).

**Decisions**

- **Fixed places instead of an allocator:** the counts of each list are in the manifest, so the size of the buffer is known when the world loads. The plan had pages that are given back and used again.
- **The nearest sector first, of each its cells and then its props.** With all ground first, a camera that keeps moving could keep the props away for good.
- **Rocks keep one pixel of error,** though dense fields of them are over the level tolerance: 0.9 to 2.4% of the pixels differ from whole meshes by more than 8 of 255, and 0.5% may. Each rock has an edge. Half a pixel comes to 0.4 to 1.5% and nearly twice the camera's triangles.
  Anti-aliasing (M16.14) works on such edges.

| Acceptance | |
|---|---|
| The gate's limits in every frame of the path | ✅ below, without a window |
| No missing cell in real time | ✅ On the owner's PC in [M16.16](#m1616-the-whole-gate) |
| Made in at most 5 minutes, flown without a window in at most 10 | ✅ 12.8 s; 9 min 51 s with a minute of building, while others built on the machine |
| Recording and main thread as fast with the props as without, within 0.1 ms | ✅ 0.03 and 0.06 ms, on the owner's PC in [M16.16](#m1616-the-whole-gate) |
| Loading and leaving 1,000 times leaves no prop and no gap, and uploads nothing again | ✅ `prop_pages_have_one_place_and_one_copy` |
| `fly` names the cell when a list is late | ✅ `--late props:-22,-22:50` names the 16 cells of that sector and no other |
| A new trace of the parity suite over props, native and in WASM | ✅ `props` |

| The flight without a window | Most in any frame | Limit |
|---|---|---|
| Calls | 35 | 64 |
| Triangles | 2.29 million | 3 million |
| GPU memory | 671 MB | 3 GB |
| Process memory | 1.41 GB | 6 GB |

**Deferred ledger**

- **The flight and the benchmark on the owner's PC** were left open. ✅ Done in [M16.16](#m1616-the-whole-gate), with a baseline for the new scenes.
- **A click in the editor goes through a prop** and selects what is behind it. Placing them by hand is not in M16.
- **A prop's `.mesh` file that changes on the disk** shows once the scene is loaded again, and once the editor starts again if something else in it uses the file.
- **A prop does not follow the ground:** its height is in its list, so whoever changes the heights under it writes the list again.
- **The pak of the big world is twice as large,** 347.8 MB, for each cell holds the triangles of its rocks. 263 cells lie beyond the world's edge, for rocks that reach over it.

### M16.13 Shaders ahead of time
**Status:** ✅ **Complete** (2026-12-31), in [#199](https://github.com/nstoilov99/crusty-engine/pull/199). Closes CRU-211 and CRU-101.

**Goal:** no C++ compiler project in the build.

**What changed**

- **`cargo xtask shaders` compiles all 38 shaders** with `glslc`, and the SPIR-V is in Git, 296 KB. The build only reads it. The gate on Linux compiles again and compares.
- **`crates/vulkano-shaders` is that crate without its compiler,** and makes the Rust types from the SPIR-V as before. No release of Vulkano without `shaderc` is out.
- **The editor's hot reload calls `glslc`** and keeps its three pipelines. Without `glslc` it says in the Console what to install.
- `deferred/shaders.rs`, which no module included, is gone, and so are CMake and Ninja from CI.

**Decisions**

- **A copy of the crate instead of a build script:** the types stay as they were to the last name, and nothing that uses the macro has to change when Vulkano drops `shaderc` itself.
- **The compiled files have no debug information,** or they would hold the whole source. Names stay, for the types need them.
- **`spirv/sources.txt` has a fingerprint of each source.** A test compares them on every system, also without `glslc`, so a forgotten `cargo xtask shaders` shows before the gate on Linux.
- **Another version of `glslc` is allowed, with a message,** to try a change on Windows with that of the Vulkan SDK. What is committed has to come from the pinned one.

| Acceptance | |
|---|---|
| `shaderc`, `shaderc-sys` and `cmake` gone from `Cargo.lock`, `CMAKE_POLICY_VERSION_MINIMUM` from every script | ✅ |
| No image changes | ✅ `verify`: 78 of 78, and each of the 181 pictures that the run before the change has too differs from its golden by exactly as many pixels as there |
| A build from nothing is not slower | ✅ 5 min 1 s against 5 min 16 s, and 27% less processor time (1,611 s against 2,217 s): the client with the editor, both at once with 7 jobs each, while others built on the machine |
| A checkout without the Vulkan SDK builds and runs | ✅ built on Linux without the SDK, `glslc`, CMake and Ninja |

**Deferred ledger**

- **Whoever changes a shader on Windows** needs Ubuntu 24.04 (WSL, or the build server) for the files to commit.

### M16.14 Temporal anti-aliasing
**Status:** ✅ **Complete** (2026-12-31), in [#202](https://github.com/nstoilov99/crusty-engine/pull/202) (the harness), [#203](https://github.com/nstoilov99/crusty-engine/pull/203) (one owner of the last frame), [#205](https://github.com/nstoilov99/crusty-engine/pull/205) (grid, lines and outline) and [#206](https://github.com/nstoilov99/crusty-engine/pull/206) (the resolve). Closes CRU-212, CRU-148, CRU-160 and CRU-163.

**Goal:** edges stand still and look smooth.

**What changed**

- **Each frame is drawn at another of 8 places in the pixel and joins the mean of the last ones** (`resolve_pass.rs`, `resolve.frag`), after the particles and before bloom, exposure and tone mapping. Up to 20 frames count where nothing moves, 10 elsewhere.
- **The harness has a reference:** `--supersample` draws a captured frame 16 times. A scenario asks for a similarity with it, over the whole picture and at the edges, and that nothing is left where a thing was (`trail`).
- **`LastFrame` alone decides whether a frame goes on from the last one.** A respawn, and a correction of the own player by more than 5 m, begin a new picture.
- **Grid, debug lines and outline** are drawn after the resolve, without a jitter, and read a depth of the scene that has none either (the meshes are drawn once more for it).
- **Exposure measures the resolved picture** (CRU-163), and `ssao_intensity`, which nothing read, is gone (CRU-160).

**Decisions**

- **What is thinner than a pixel has a memory of its own.** Holding the mean to the colours around the pixel is what keeps ghosts away, and it also wipes out a wire that this frame missed. How much something stood out in two directions or more is remembered for a few frames, but not where it moves against what is behind it.
- **The edge of what moves is remembered too:** if the last frame had one and this frame does not, the mean is dropped. The depth alone does not tell for a thing that is never the whole 3 x 3 pixels.
- **No sharpening:** the ground is similar enough without it, and a fixed step would sharpen what stands still as well.

| Acceptance | |
|---|---|
| Still pictures like the reference: at least 0.95, and at the edges 0.98 | ✅ `verify`: `reference_ssao` 0.9994 and 0.9933, `greybox` 0.9995 and 0.9960, wires and leaves 0.9989 and 0.9956 |
| Nothing left of what has gone, 8 frames and 1 s later | ✅ `falling_after_smooth`, `spark_after_smooth`: 0 pixels |
| A cut shows no trace in its first frame | ✅ test: the same, bit by bit, as a first frame |
| With the setting off, images are unchanged | ✅ `verify`: every scenario from before runs with it off, and no picture changed by the resolve |
| The ground stays sharp while the camera turns: at least 0.9 | ✅ 0.9922, held at 0.98 |
| At most 0.3 ms at 1920 x 1080 on the RTX 5080 | ✅ 0.122 in `big_world`, 0.105 to 0.122 in all scenes at 100% ([M16.16](#m1616-the-whole-gate)) |

**Deferred ledger**

- **A wire thinner than a pixel flickers while the camera walks past it,** as it did before. Holding it needs the way that it went, which a frame that misses it does not know.
- **A line without a velocity,** such as a wire's shadow that moves, is too weak, and a fine crease on a moving character too light.
- **Something a pixel wide that starts from rest by several pixels in one frame,** right beside what stays, leaves a trace there.
- **The ground has 80 to 90% of the contrast of the reference.** A mip chosen a little finer would help; M16.15 has to choose it anyway.

### M16.15 Upsampling
**Status:** ✅ **Complete** (2026-12-31), in [#209](https://github.com/nstoilov99/crusty-engine/pull/209). Closes CRU-213.

**Goal:** a slower card draws fewer pixels and shows nearly the same picture.

**What changed**

- **The scene is drawn at 50 to 100% of the picture's size each way,** and the resolve of anti-aliasing writes the picture at its full size. The setting `render_scale_percent` is in the quality presets, in the editor under View, and `--render-scale` headless.
- **Render size and output size are two values:** the scene has the first; the resolve, bloom, exposure, tone mapping, what is drawn over the picture, levels of detail and streaming have the second.
- **Textures are as fine as the picture shows them,** by a bias of the mip, and for the painted ground by its derivatives.
- **The preset `floor_67`** is the floor with a scene at 67%, and the benchmark `big_world_67` measures it.

**Decisions**

- **A frame counts by how near its texel is to the pixel,** and not as a whole. So the mean takes most from the frames that saw this pixel, and needs no other number of frames for each scale.
- **At 100% the shader takes the way of M16.14,** so that no golden changed.
- **Only a resolved frame is drawn smaller.** Without anti-aliasing, in wireframe and in a debug view it is 100%: nothing would fill in the pixels.

| Acceptance | |
|---|---|
| At 67% like the native picture: at least 0.92, on every golden whose scene stands still | ✅ `verify`: `greybox` at five hours 0.9986 to 0.9998, `prefab_links` 0.9951, `wires` 0.9971; and of those that move, a walking character 0.9994 and a turn over the painted ground 0.9949 |
| At 100% the picture of M16.14, byte for byte | ✅ `verify`: no picture changed |
| A changed scale or window size, odd ones included, without a validation error | ✅ `smoke` goes through 67, 50 and 100% twice, and to a window of 1119 x 629 |
| No trail of a moving object and a turning sky at an odd size and 67% | ✅ tests of `resolve.rs` at 321 x 181 |
| At most 0.4 ms at 1920 x 1080 on the RTX 5080, with `floor_67` | ✅ 0.131 in `big_world_67` ([M16.16](#m1616-the-whole-gate)) |

**Deferred ledger**

- **While the camera turns, the picture is off by 1.8 times as much as at 100%:** what comes into view has been seen by few frames.
- **A wire about a pixel wide fades before something that slides 0.3 m behind it,** to 36 to 59% at 67%
  and 28 to 43% at 50% (#215). Elsewhere it keeps 83 to 109%. That it was up to 2.6 times too strong,
  as this list said, was the rounding of the wall behind it.
- **At 50% a still picture flickers more,** by up to 8% of the brightest light at its edges, against 5% at 100%.

### M16.16 The whole gate
**Status:** ✅ **Complete** (2027-01-01), in [#217](https://github.com/nstoilov99/crusty-engine/pull/217). Closes CRU-214 and CRU-110, and with them M16.

**Goal:** M16 is measured.

**What the gate is about:** a world of 128 × 128 cells of 64 m around the origin, made from a seed by `cargo xtask big-world`, and a flight of 8 km along its diagonal at 60 m/s,
2 to 80 m over the ground, which looks back once. Without a window it has 535 frames: 533 steps of 15 m and a last one of 5 m. Every one of them counts. Calls and triangles are those of all five views, the
camera and four cascades. Triangles are read back from the commands that the cull wrote. Process memory is the highest that the system reports.

**The whole gate, measured once more** at `52e34e97`

| Gate | |
|---|---|
| The flight without a window: process memory at most 6 GB | ✅ 1.65 GB |
| GPU memory at most 3 GB | ✅ 0.74 GB |
| At most 64 indirect calls in each frame | ✅ 35 |
| At most 3 million triangles in each frame | ✅ 2.29 million |
| The same flight in real time on the RTX 5080: no frame lacks a cell | ✅ None in 141,973 frames. At most 4 sectors waited for cells or props, in 256 of them |
| Streaming on the main thread at most 2 ms in the worst frame, 1 ms at p99 | ✅ 0.37 and 0.20 |
| Culling at most 0.2 ms | ✅ 0.091 |
| The resolve of anti-aliasing at most 0.3 ms | ✅ 0.122 |
| The resolve of upsampling at most 0.4 ms, with a scene at 67% | ✅ 0.130 |
| The whole GPU frame at most 3 ms | ✅ 0.752, and 0.690 with a scene at 67%. No measured frame takes more than 0.943 |
| Fine geometry 16 km away is the shot at the origin | ✅ `verify`, `reference_16km` |
| Terrain collision passes the parity suite of client and server | ✅ On a live server, native and in WASM, in M16.8 and with props in M16.12; its native half runs in every test run |
| A touched texture cooks again only what depends on it; no pak is wholly in memory | ✅ `crates/cook/tests/content.rs`; `reading_an_entry_reads_only_its_bytes` |
| A packaged game shows its scene, with its materials and playing animations | ✅ `verify --packaged`, `main` and `locomotion_demo` among its 16, on Linux and on the RTX 5080 |
| Its pak holds no model source and no RON | ✅ `crates/cook/tests/content.rs` looks at every entry |
| A fresh checkout without an import cache passes `verify` | ✅ CI on Linux and on Windows, which removes the cache of its tests first, since this PR |
| Anti-aliasing: still pictures at least 0.95 like the reference, and nothing left of what has passed after one second | ✅ At least 0.9989, and 0 pixels |
| Upsampling at 67%: at least 0.92 like the native picture | ✅ At least 0.9949 |

Times are p50 in ms on the RTX 5080, at 1080p and the floor preset, over the whole flight: 16,666 frames of 0.008 s, without the first 60, the slower of two release runs. `bench` times only the 460 m with the most triangles,
`big_world` in the baseline: 0.870 ms for the GPU frame. `verify` (114 of 114) and `smoke` (3 of 3) passed there and on Linux, without a validation error.

**What earlier tasks left for the owner's PC:** the flight in a window (M16.9, M16.10, M16.12) is in the table. Props cost the main thread 0.06 ms and the recording 0.03 ms (M16.12 allows 0.1):
`big_world` against `big_world_ground`. `crowd` (M16.11) is slower than before M16, see below.

The old scenes there, p50 and p99 in ms, before M16 → now:

| | GPU, whole frame | Its shadow passes | Main thread | Recording |
|---|---|---|---|---|
| `locomotion` | 0.207, 0.218 → 0.336, 0.347 | 0.023, 0.023 → 0.023, 0.024 | 0.195, 0.222 → 0.200, 0.226 | 0.225, 0.255 → 0.254, 0.281 |
| `greybox` | 0.279, 0.325 → 0.418, 0.454 | 0.053, 0.059 → 0.045, 0.052 | 0.172, 0.202 → 0.185, 0.214 | 0.238, 0.268 → 0.249, 0.275 |
| `crowd` | 1.446, 1.453 → 1.726, 1.734 | 0.605, 0.606 → 0.612, 0.613 | 0.443, 0.504 → 0.451, 0.521 | 0.247, 0.288 → 0.262, 0.298 |
| `reference_ssao` | 0.381, 0.423 → 0.510, 0.553 | 0.023, 0.023 → 0.023, 0.024 | 0.196, 0.225 → 0.197, 0.225 | 0.239, 0.270 → 0.258, 0.282 |
| `bench_10k` | 0.289, 0.304 → 0.362, 0.377 | 0.095, 0.104 → 0.055, 0.061 | 1.149, 1.256 → 1.122, 1.216 | 0.245, 0.282 → 0.258, 0.291 |
| `bench_100k` | 1.057, 1.150 → 0.531, 0.589 | 0.493, 0.562 → 0.055, 0.078 | 21.11, 23.87 → 18.76, 20.42 | 0.499, 0.561 → 0.531, 0.596 |
| `bench_lights` | 0.611, 0.752 → 0.757, 0.912 | 0.100, 0.105 → 0.059, 0.063 | 1.199, 1.310 → 1.181, 1.294 | 0.247, 0.297 → 0.261, 0.305 |
| `bench_empty` | 0.113, 0.115 → 0.219, 0.220 | 0.013, 0.013 → 0.013, 0.013 | 0.141, 0.168 → 0.141, 0.166 | 0.194, 0.223 → 0.186, 0.214 |

**Most are slower on the GPU,** by more than the 5% and 10% of `bench --check`. (It compares nothing itself here, for M16 changed the presets.) In every scene 0.11 ms are the resolve of anti-aliasing. Two things come on top:

- **`crowd`:** its geometry takes 0.15 ms longer. That fits that each character is skinned twice, in this pose and the last, for its velocity. It was not measured apart.
- **`bench_lights`:** its lighting with the clusters takes 0.427 ms instead of 0.351, where 1.5 are allowed. With 1,024 lights the lighting waits about 0.1 ms once any pass is recorded in the place of the
  resolve. It is not the jitter, not an image that the resolve reads, and not the clusters. What the card waits for is not known.

`bench_100k` takes half the time, for its levels of detail. The owner accepted these times on 2027-01-01,
and `benchmarks/baseline-5080.json` holds them.

**The demo** is the flight seen from six places. The command gives the last frame of 36 at 60 in a second, after the pictures of the frames before it have gone into it:
`game --headless --flight <s> --frames 36 --dt 0.0166667 --preset floor --capture-frames 35 --capture <folder>`, in `big-world/128/game` of the target folder, where `cargo xtask fly --headless` has put the pak and the preset before, into another folder for each, with 10, 32.5, 55, 72.5, 95 and 117.5 for `<s>`.

**Deferred ledger**

- **Why the lighting of 1,024 lights waits 0.1 ms** is to be found, as the owner asked: CRU-263.
- **CRU-244** (one type for a frustum) stays in the backlog. It changes nothing that one sees.
- **A frame that is recorded and never submitted** leaves new images in a wrong layout: CRU-260, older than M16.
- **Pictures of the headless flight have a faint smear behind stones:** its steps are 15 m, and the mean of the last frames cannot follow them. At 60 frames each second there is none.
- **Left out of M16 on purpose:** caves and overhangs, grass that covers the ground, water (CRU-253), roads, occlusion culling (CRU-251), virtual texturing, props placed by hand in the editor, and the big world on a server, with
  collision that streams to a client on it.

---

## M17: Server scale II

### M17.1 Collision from a table
**Status:** ✅ **Complete** (2026-12-28), in [#105](https://github.com/nstoilov99/crusty-engine/pull/105) (SpacetimeDB 2.19.0) and [#106](https://github.com/nstoilov99/crusty-engine/pull/106) (the table).

**Goal:** one module that runs any part of the world.

**What changed**

- **SpacetimeDB 2.19.0,** which has up to 16 calls between databases under way at once.
- **The module holds no collision any more** and is 1.4 MB instead of 5.7 MB. A private table has
  the bytes of each cell, and one row, the collision set, says which of them are in use.
- **The owner of the database gives it its collision,** one cell for each call, and the last call
  switches to the new set. Until a first set is complete nobody comes in and nothing moves. After
  that, play goes on with the old set until the last call.
- **`host`, `server-gate` and `publish.ps1` do it after the publish,** by one program, which looks
  at the cooked files before. The same collision again sends nothing.
- **The client shows why a server did not let it in,** and leaves when the server changes to other
  collision than its own.

**Decisions**

- **A cell is stored by the hash of its bytes,** and the set lists the cells it needs. Rejected: the
  world's hash in every cell's row, as planned: a cell that did not change would be written again
  for each new world.
- **The set is built before anything is written.** A cell that cannot be read, one that is missing
  and two for the same place all leave the old set in use.
- **Our own program sends the cells.** `spacetime call` takes them on the command line only, and
  that is too short for a cell. The program gets the login on its standard input, where no other
  user can read it.
- **Nobody who rests is woken by new ground.** A game client leaves when the ground changes, and
  who comes in is settled anyway.
- **No new protocol number:** the tables are private, and an old client works with the new server.

| Acceptance | |
|---|---|
| The WASM parity suite and the live tests with collision from the table | ✅ The 23 live tests of `acceptance.rs`, twice, the parity suite among them |
| A fill that stops halfway lets nobody in and goes on when repeated; changed collision takes effect while people walk; the same again sends nothing | ✅ Live, `cargo xtask collision-check` |
| A client with other collision is refused | ✅ Live, when it connects and when the collision changes |
| uniform-250 holds the M13 bars | ✅ One run of 10 minutes, below. Not the whole gate of M13.4 |
| The first tick after a publish is no slower | The same within a fraction of a millisecond, 12 publishes each with 50 bots: the store takes 17.0 ms (median) from the table and 16.7 ms from the module; the tick that builds it at most 19.2 against 18.7 ms |
| `publish.ps1` | **Not run.** `cargo xtask fill-collision`, which it calls, was tried with the address of a local server, and not on one elsewhere |

**uniform-250,** on the agent machine; before is #105:

| | Bar | before, 3 min, two runs | after, 3 min | after, 10 min |
|---|---|---|---|---|
| Ticks per second, worst minute | 19.5 | 20.0 / 20.0 | 20.0 | 20.0 |
| `move_tick` p95 | 35 ms | 5.89 / 5.74 ms | 5.79 ms | 5.82 ms |
| `move_tick` maximum | 50 ms | 6.8 / 6.3 ms | 6.33 ms | 6.95 ms |
| Round trip p95 | 80 ms | 10.4 / 10.2 ms | 9.81 ms | 10.3 ms |
| Predictions corrected | none | 0.6% | 0.5% | 0.5% |
| Server memory, highest | none for this run | 510 / 516 MiB | 486 MiB | 492 MiB |

**Deferred ledger**

- **No way back to a module from before this task** without `--wipe`: SpacetimeDB does not remove a
  table that has rows. It refuses, and the players stay.
- **Ground raised by more than 80 cm** leaves a player who logged out there inside it. The server
  pushes nobody out further than that, as before.
- **A new world needs every player's build first.** Clients with the old one are refused, as before.

### M17.2 Many zones
**Status:** ✅ **Complete** (2026-12-30), in [#131](https://github.com/nstoilov99/crusty-engine/pull/131) (the identity contract), [#135](https://github.com/nstoilov99/crusty-engine/pull/135) (module and tools) and [#176](https://github.com/nstoilov99/crusty-engine/pull/176) (the game client). Closes CRU-178.

**Goal:** the same module runs as one zone or as four, and a client can play in any of them.

**What changed**

- **A zone is a database.** The table `zone` lists all zones of the world and is the same in each. A database finds its own by its
  identity, and holds only the collision of its cells and of those around them.
- **`cargo xtask host --zones`** publishes one for each zone of the world manifest: `<world>`, `<world>-1` and so on. A world may
  only grow, and a wipe is one of the whole world.
- **A real player begins in zone 0.** Connecting makes no account. Until M17.4 a login for tests can get a
  character in any other zone.
- **Each zone has a spawn point** in the manifest: players start and respawn there, and its NPCs walk around it.
- **One login for each server and world.** Before, each database name had its own.
- **The client knows people and not numbers.** `ActorId` is who a player or an NPC is, `ActorRef` one life of them, `NetId` one
  life of a row of one zone. Proxies, targets, interpolation and tombstones go by them, and `REALM_ID` is gone.
- **Protocol 9.** Databases from before need another name or `--wipe`.

**Decisions**

- **A zone gets the whole world's list of cells** and works out its own part, so that all zones have one hash for the world and one
  client build fits them all.
- **What a world may become is checked twice:** by `host` before it publishes anything, and by the module.
- **The number of a zone comes from the manifest** and never changes. The greybox's were given out anew once, so that zone 0 has the
  world's spawn point.
- **`cast_ability` still takes an `entity_id`.** The client looks up the row of its target. M17.6 changes the call.

| Acceptance | |
|---|---|
| A player in each of four zones, with the same identity rules as in one; looking into a zone makes no account; a call meant for neighbours is refused | ✅ Live, `cargo xtask zones-check` |
| A login from before is still used | ✅ Live, the same |
| A zone of four holds exactly its cells and their margin | ✅ Live, the same: the private table against the cooked files |
| After `kill -9` and `host --zones` all four zones tick without a client | ✅ Live, the same |
| With one zone the live tests and uniform-250 are unchanged | ✅ 23 of 23. One run of a minute: `move_tick` p95 5.65 ms and at most 6.2 ms, round trip p95 10.3 ms, nobody disconnected |
| The game client in another zone | ✅ Live on the agent machine, on a virtual screen: with `--world` and `--net-id` it joins zone 0 and zone 2, and sees that zone's NPCs. A player's own login is refused in zone 2, with the reason. Nobody has played there by hand |
| Two rows with one `entity_id` in two zones are two people | ✅ `a_proxy_is_of_a_person_and_not_of_a_number`. Live from M17.3 on, which is the first with two connections |

**Deferred ledger**

- **`dev_new_character`** goes away with M17.4, which starts with wiped databases. ✅ Gone since [M17.4](#m174-handoff-on-the-server).
- **Beyond its margin a zone has no ground,** and whoever walks there falls, until M17.4 builds the wall.
- **Two clients that start for the first time with one login at the same moment** each become a player, and one login is stored, as before.
- **A zone's database that somebody deletes and publishes by hand** has its old identity and looks as if it had never been filled. `host`
  does not do that.
- **`net_bots` and `server-gate` know one zone,** until M17.3. Offline players outside it are refused.
- **`OnlinePlayer` and `active_cast_of`** in `game_client_net` name somebody by the bare `entity_id`. That is enough for one connection; M17.3, which has several, gives them the `NetId`.

### M17.3 Seeing across a seam
**Status:** ✅ **Complete** (2027-01-01), in [#212](https://github.com/nstoilov99/crusty-engine/pull/212) (what the others need), [#213](https://github.com/nstoilov99/crusty-engine/pull/213) (the links) and [#214](https://github.com/nstoilov99/crusty-engine/pull/214) (the load tests). Closes CRU-179.

**Goal:** a player near a border sees the other side as if there were none.

**What changed**

- **The client has a connection to each zone near it** (`Link`), and makes one picture of them. Those next to its own only look: no login, no
  account, no input.
- **Each connection has its own clock,** used for everything that comes from it.
- **A neighbour that goes away takes its players with it,** and the player's own session goes on.
- **All connections of a process share one runtime.** Before, each had a thread of its own, and to drop one stopped the game.
- **`cargo xtask server-gate seam-250` and `seams-500`** run several zones, and say how old the players beyond the worst border are. `seam-250`, where everybody
  sees everybody, also says for how long one was out of sight and whether one was there twice; `seams-500`, whether links open and close over each border.
- **`cargo xtask fill-collision` is `fill-world`.**

**Decisions**

- **A link is a type of its own and not a second `SpacetimeNetClient`,** which would have brought a second login and its files.
- **A neighbour that does not match stays connected** and shows nothing. The zones of a world are filled one after the other, so it matches a moment later.
- **It opens at one cell from what the zone holds and closes at two.** Before it is open nobody is seen, a price that ADR 0006 names.
- **Load tests at a border do not cast.** Whoever dies comes back at a spawn point, far from it.

| Acceptance | |
|---|---|
| Two players 10 m apart over a border, one in each zone at the corner, two with one `entity_id`, and one 2 m outside their zone see each other | ✅ Live, `cargo xtask zones-check` |
| Pacing along a border opens and closes nothing | ✅ Live, the same |
| A neighbour that goes away or refuses the login, and comes back | ✅ Live, the same, with a proxy between client and server |
| Two game clients on two sides, by script | ✅ Live on the agent machine, on virtual screens: each shows both characters, and one walks in both windows |
| 250 bots around one border: age of the others p95 at most 250 ms | ✅ `server-gate seam-250`, 5 minutes on the agent machine: 51 ms over the worst border. At most 204 ms between two sights of somebody (a bot looks five times a second), and nobody was there twice. Server 0.7 cores and 539 MiB, bots 1.7 cores and 1,110 MiB |
| 500 bots along the borders of four zones: late inputs at most 1% | ✅ `server-gate seams-500`, 5 minutes, the same: 0%. Age over the worst border 53 ms (p95), and over the rarest one links were opened 183 and closed 188 times. A link was usable 51 ms (p95) and at most 88 ms after it was wanted. Server 2.0 cores and 1,297 MiB, bots 4.9 cores and 3,780 MiB. No second computer is needed |
| `uniform-250` as before | ✅ 3 minutes each, before and after: `move_tick` p95 5.31 ms both times, round trip p95 8.8 and 8.6 ms, server 0.5 cores both times |
| Over a real network, with real delays | **Not run** |

**Deferred ledger**

- **A server that takes a connection and never answers** keeps that neighbour closed until the program ends. After 15 s the client says so. The SDK's
  `build()` cannot be stopped.
- **`NetEvent::Neighbour` is only printed.** The player is not told that a neighbour is gone. ✅ They are at its border, since [M17.5](#m175-handoff-in-the-client).
- **Who dies in the moment in which one goes out of range** is out of sight and not dead.
- **`dev_new_character`** still makes the characters of tests in the other zones, until M17.4. ✅ Gone since [M17.4](#m174-handoff-on-the-server).

---

### M17.4 Handoff on the server
**Status:** ✅ **Complete** (2027-01-01), in [#220](https://github.com/nstoilov99/crusty-engine/pull/220) (the walls), [#221](https://github.com/nstoilov99/crusty-engine/pull/221) (the handoff) and [#223](https://github.com/nstoilov99/crusty-engine/pull/223) (faults and load). Closes CRU-180.

**Goal:** no crash and no publish loses a player or doubles one.

**What changed**

- **A player who walks 4 m out of their zone is handed over to the next one,** by decisions 1 to 6 of [ADR 0006](../adr/0006-zone-databases-and-handoff.md): one call, whose result ends it, and a
  question if the result got lost. With them go the account, the place and the speed, hp, mana, cooldowns, `epoch` and the last applied input.
- **A border is open or closed.** A closed one is a wall 3 m outside. There is another wall a metre before the end of a zone's collision. Both are in the movement step.
- **The limit of players in a zone is a setting,** 250 by default (`set_player_limit`). Whoever lost the connection keeps their place for a minute.
- **The client follows its player** and brings the inputs that have no answer. A login is led to the zone that has the player.
- **`cargo xtask handoff-check`** kills and updates zones while 50 players cross, and audits the logs and rows of all zones. The bots of `server-gate seams-<bots>` cross too, and end
  with the same audit.
- `dev_teleport` into a neighbour is a handoff. `PROTOCOL_VERSION` is 11: databases have to be wiped.

**Decisions**

- **The player travels as bytes with a version.** SpacetimeDB compares the whole type of a parameter, so with typed ones two zones that are updated one after the other could not hand over in between.
- **A public row, `arrival`, tells the client which zone waits for it.** The `transit` row can come and go between two of its frames.
- **The old zone's rows stay as they were before the step over the border,** so a rollback needs nothing but to delete the `transit` row.
- **The client takes the row with the most handoffs** while both zones have one.
- **The wall is inside the step and not after it,** or a player who slides along it would hang in the air.
- **A zone tells its neighbours for how many players it has room,** and not how many it has.
- **The client's part came here from M17.5:** keeping the inputs and following the player. The bots needed it, and a second client only for tests would have been thrown away.

| Acceptance | |
|---|---|
| Cross and come back with every field compared; A to B to A while A has no result; a login with an old memory and one in the new zone; the corner; a full zone; a client that leaves in transit, and one that cannot connect to the neighbour; two logins at once; a second login during a handoff | ✅ Live, `cargo xtask zones-check`, `handoff.rs` and `seams.rs` |
| A result reducer that fails, after an admission and after a refusal | ✅ Live, the same |
| 20 kills with 50 handoffs under way, and both a call not yet run and a result not yet back were hit | ✅ `cargo xtask handoff-check`: 2 to 50 of them were hit by each kill, and both kinds by half of the kills. Nobody was missing or there twice |
| The old zone and the new zone published anew, with and without disconnecting | ✅ The same. 12 publishes, each of the four cases three times, and each case met calls that had not run and results that were not back. A zone stood still for at most 4 ms. 50 players went back and forth all the time in place of one crossing together, because nobody can time a publish to the 0.1 s that one takes |
| Players return after a restart where the zone's rows had them | ✅ The same: each of the 50 after each kill, to 5 cm |
| 50 players who cross in the same tick: p95 at most 500 ms | ✅ The same: 89.5 ms (half of them 61 ms) in 300 handoffs, from letting go to the first input in the new zone |
| In transit for at most 5 s, with the time in which the server is down | ✅ The same: at most 3.2 s over a kill, with the server down for at most 0.13 s, and 1.7 s over a publish. 2 s of it is the time that a zone waits for a client which does not come |
| `seams` with crossings | ✅ `server-gate seams-500`, for 3 minutes and not the gate's full time: 1408 players handed over, p95 89 ms to the first input, none rolled back, nobody missing or there twice, no link lost, 20 ticks a second in each zone |
| Over a real network, with real delays | **Not run** |

**Deferred ledger**

- **What a player sees of it** is M17.5: the prediction at the walls and over a handoff, one proxy for somebody who crosses, and what the client says at a full zone. ✅ Done in [M17.5](#m175-handoff-in-the-client).
- **A handoff to a zone that goes silent in that moment** leaves the player in transit until it answers. The border closes 2 s after the last sign of life, and a call cannot be taken back (ADR 0006, decision 1).
- **After a start of the server a zone sleeps until somebody asks it,** and its handoffs wait with it. `host` wakes all zones. A server elsewhere needs something that does.
- **The reducers for tests** (`dev_teleport`, `dev_damage`, …) can still be called by anybody. They go before a server is public.
- **A player who touches a low ledge diagonally slides along it** and does not step up, older than this task: CRU-279.

---

### M17.5 Handoff in the client
**Status:** ✅ **Complete** (2027-01-01), in [#227](https://github.com/nstoilov99/crusty-engine/pull/227) (the plan, and what the reviews of M17.4 left), [#228](https://github.com/nstoilov99/crusty-engine/pull/228) (the prediction) and [#229](https://github.com/nstoilov99/crusty-engine/pull/229) (what others see, and the notices). Closes CRU-181.

**Goal:** a player crosses a border and notices nothing.

**What changed**

- **The prediction goes over a border without a jump,** and stops at a closed one where the server does.
- **Others see one player who walks on.** Their figure stays, whichever zone's change comes first, near and far.
- **The game says why one cannot go on or join:** the area ahead is full or not available, the server is full or does not answer, the connection was lost, somebody joined with the same login, or the
  game's version does not fit.
- **A server that never answers does not stop the game any more.** The connection is opened on a thread.
- **The bots of `server-gate seams-<bots>` measure the position error around each handoff,** with a bar of 0.5 m for the worst. Also around one that is rolled back.
- `PROTOCOL_VERSION` is 12: databases have to be wiped.

**Decisions**

- **The client works out the walls by the server's own rule,** with the same code for where they are, and gives them to the prediction before it handles the frame's answers.
- **The inputs go to the new zone right behind `take_over`.** To wait for the session costs a round trip, and with 450 ms of delay more inputs than the queue holds: 3.6 m of error in a control.
- **One row for each player leaves `game_client_net`.** So nothing in the game has to know that there are zones.
- **A player who may be under way is shown where they were last seen,** for up to 5 s. Without that, both observers with a late zone lose the figure, in a control.
- **The interpolation starts anew from the pose on the screen.** Rejected: to shift the old samples by the difference of two clocks, each of which can be unknown.

| Acceptance | |
|---|---|
| At most 0.5 m off in the bots' handoffs | ✅ `server-gate seams-500`, for 3 minutes and not the gate's full time: 1403 players handed over, 0.2 m off at p95 and 0.4 m at most; nobody missing or there twice, no link lost, 20 ticks a second in each zone |
| At most 0.5 m off at a sprint, in a jump, while stopping, over two borders in one go, and with 400 to 500 ms of delay | ✅ Live, `crossing.rs` (`cargo xtask zones-check`), each also over a relay that adds 450 ms: 0.00 m in nearly all cases, 0.32 m at most |
| An observer's proxy is neither removed nor made anew, whichever zone's change comes first, and when the player stops in the strip | ✅ Live, the same: observers near and far, with the old zone late and with the new one late. Unit tests of `Sight` for both orders and back at once, and of `Replication` for another row of the same life, a death, and far to near |
| 10 s against a full zone's border without corrections over 0.5 m, and in when there is room | ✅ Live, the same: 0.20 m at most |
| A recording of two clients | ✅ Two real games on the agent machine, over the border and back: the one that watches made the other's figure once and never removed it |
| The notices | ✅ Seen in the real game: area full, area not available, server full, no answer, login replaced. The others (connection lost, a version that does not fit) use the same code and were not looked at |
| Over a real network | **Not run.** The delay in the tests comes from a relay |

**Reviews:** two independent ones, of correctness (5 of 10 before the fixes) and of design (8 of 10). The first found that a client was still unknown to the next zone's borders when it ran on around a corner at once: 0.64 m off in a new
test, 0.00 m since `take_over` names the connected zones. And that whoever logged out just behind a cell's edge could be gone for those who look from far.
The second found that text for developers reached the player, and that the notices did not say what now. Not taken up: to send the walls as an event, since three callers can keep one rule, and a hold time for the
border's notice, since nobody can stand still where it begins without walking there on purpose.
A re-check of the fixes (7 of 10) found five small things, all fixed: the largest was that a zone did not hear of a neighbour that the client lost while that zone took it over.

**Deferred ledger**

- **A server that takes a connection and never answers** keeps one thread and one socket of the client for each time that somebody tries, until the program ends. The SDK's `build()` cannot be stopped.
- **A border that closes just as somebody is in the strip before it** costs up to 1 m once.
- **No handoff was rolled back in the load test,** so the error around one is known only from the rule: the player walks on, and is not offered again for 1 s. M17.7 has faults in the runs beside the gate.
- **A neighbour that is late by more than the delay with which others are drawn** shows a player who crosses as standing for that long, and then further on.
- **Once a session has ended, the others stand still** behind the notice, as before this task.
- **Somebody who crosses at the far end of the far ring can disappear there,** if the client has no connection to the other zone yet (since M17.3).

### M17.6 Fighting across a seam
**Status:** ✅ **Complete** (2027-01-02), in [#232](https://github.com/nstoilov99/crusty-engine/pull/232) (the plan, targets, and bolts in whole steps), [#233](https://github.com/nstoilov99/crusty-engine/pull/233) (attacks over a border) and [#234](https://github.com/nstoilov99/crusty-engine/pull/234) (the load test). Closes CRU-182.

**Goal:** a border protects nobody.

**What changed**

- **Strike, Firebolt and Nova hit over a border as within a zone,** also an NPC, a target that crosses during the cast or the flight, and one whose client is not in the new zone yet.
- **A target is named by who they are** (`Target`), and not by the number of a row, in the client, the HUD and the call.
- **A bolt is one bolt in every zone it gets to,** and the client draws one.
- **`cargo xtask server-gate fight-<bots>`** lets bots fight over a border. Each zone counts what it sent and what hit.
- The range of an ability is at most 47 m; it was 100 m. `PROTOCOL_VERSION` is 13: databases have to be wiped.

**Decisions**

- **The target's zone decides, with the numbers of the caster's zone.** All attacks of a movement tick go to a neighbour in one call, as bytes with a version.
- **Nobody is hit in transit, and nobody gets away by it.** Who arrives is tested against what got there meanwhile. Rejected: to hit the frozen rows and send the hit after them, because with a result that got lost
  that is somebody who is long elsewhere.
- **What a player was hit by goes along with them.** Rejected: to ask the other zones, which takes longer than a bolt.
- **Bolts fly in steps counted from the launch.** Rejected: to correct the copies, as two zones would then have two truths for some 10 ms in each step.
- **The live tests of borders run on a server in memory.** On disk, beside other programs, it stood still for over a second, and then borders close as they should.

| Acceptance | |
|---|---|
| Each ability over a border hits, and is refused out of range and at somebody dead, Strike and Firebolt also behind a wall | ✅ Live, `fights.rs` (`cargo xtask zones-check`): the same duel within a zone and over the border in both directions, and the wall in the greybox that stands across one |
| A Firebolt at somebody who crosses during the cast or the flight, or whose caster crosses, hits as in one zone, at the corner too | ✅ Live, the same, with the crossing moved in small steps from before the cast to after the hit; also with the zones' calls held back, with results that got lost, and with a handoff that is refused |
| A caster who crosses during the cast loses it | ✅ Live, the same |
| Nobody is hit twice, with players who cross while a Nova is under way | ✅ Live, the same. Control: without the hits that travel along the Nova takes 30 and not 15 |
| One death and one new life, and an attack that arrives after it does nothing | ✅ Live, the same |
| Two zones with other numbers, and a publish before the bolt hits | ✅ Live, the same: the numbers of the first zone in both |
| 100 bots who fight: hits in both directions, at most one call a tick and neighbour, the uniform bars in both zones | ✅ `cargo xtask server-gate --runs 1 --minutes 3 fight-100`, 2027-01-02, with nothing else on the machine: in the worst minute of each zone at least 141 Strikes, 82 Firebolts and 2074 Nova hits from beyond, never a second call to a zone in one tick, 20 ticks a second, `move_tick` p95 0.9 ms and at most 1.5 ms, a round trip of 4 ms. Nobody missing or twice |
| By hand in the game | **Not run** |

**Reviews:** two independent ones, of correctness (5, 6 and 7 of 10 in three rounds) and of design (6.5, then 7.5). The first round found that an attack could get to the next zone before the player did and was lost there, that somebody who ran towards
a late Nova was missed, that a bolt could skip whoever stood nearest, and that a zone which had stood still let old bolts hit a new life. The second found that a late copy could hit somebody 8 m before the one who was hit, and that several refused
handoffs in a row led farther than 17 m outside, where a wall is now. The last one found that word from another zone could bring back a bolt that was too old. All of that is fixed, most of it with a live test that fails without the fix.
The design review gave the server's part its files and the order between them. Not taken up: an answer for each bolt before it does damage, which would end double hits for good, but delay every hit near a border.

**Deferred ledger**

- **A bolt can hit two people of two zones** who stand within two ticks of flight along its way (3 m for a Firebolt), until both zones know of the first hit. With late calls between the zones they can stand farther apart.
- **An attack at somebody is lost if their handoff was refused and the result of that got lost too:** their zone believes for up to a second that the next one has them.
- **An attack at somebody in another zone costs** even if it turns out to be out of range or behind something: only that zone knows, and the cast has been answered by then.
- **Nothing reaches over a whole zone:** attacks go to zones that touch. Two people 16 m and 3 m inside a zone of one cell (64 m), from opposite sides, are near enough for a Nova of 47 m and it does not hit. The abilities of today reach 25 m.
- **With zones on several hosts their clocks have to agree:** how old an attack is, and where a bolt is, goes by the clock of the zone that it comes from. M17.7 has them on one host.
- **If a zone does not answer for 1 s, attacks at its people are lost.** The same goes for bolts in a zone that stood still for so long.
- **Abilities that help others** do not go over a border. There are none yet.

---

## M18: Editor data model

### M18.1 A scene that keeps what is in it
**Status:** ✅ **Complete** (2026-12-29), in [#120](https://github.com/nstoilov99/crusty-engine/pull/120) (worlds) and [#122](https://github.com/nstoilov99/crusty-engine/pull/122) (ids, order and commands). Closes CRU-44, CRU-46, CRU-61, CRU-67, CRU-138 and CRU-161.

**Goal:** every tab runs the whole game, a save writes everything, and undo changes what it names.

**What was wrong:** no graph and no script ran in a scene opened in a second tab, and the standalone game ignored the project's
gravity and time step. A save left out a root that no panel had seen. Undo held `hecs::Entity`, so after a delete that was undone
the older steps did nothing or changed another entity, and Play emptied the history.

**What changed**

- **`game_client/src/world_setup.rs` makes every world,** for the start, a tab, a new scene and the standalone game. Plugins hand in how
  to make a resource. A changed graph, curve or script reaches every open scene.
- **Scenarios that write** get a copy of the project in `target/`, and name the files they write.
- **`scene/read.rs` reads every scene** and spawns nothing. Every entity gets an id, the same in every program. A newer file and a
  circle of parents are refused, and the open scene stays.
- **A scene in the editor is a document,** the world and the order of its roots. Add, add child, rename, move, transform, duplicate, paste
  and delete are commands on it that hold ids. What is new is selected, and a deleted entity comes back in its place.
- **"Unsaved" compares numbers of states.** The history outlives Play and Stop. A Stop that fails keeps the scene from before Play.
- **Scene shortcuts come from the key map,** the menus show its keys, and they act on the scene only while its tab has the focus. On a
  keyboard with other letters they go by the physical key.
- **A model's own materials are drawn, not written into the scene,** when an entity names none.

**Decisions**

- **Plugins are not built again for each world.** That would register systems and nodes twice.
- **Commands hold data and ids, not a copy of the whole scene.** A snapshot per step would be simpler, but costs the size of the scene for each drag.
- **An id that is missing is computed from the scene's path and the place in the file,** not drawn at random: the editor, the server's tools and a
  package have to find the same one without writing the file.
- **A direct write of the Inspector drops the redo steps** and makes every state unsaved, until M18.3 makes it a command.

| Acceptance | |
|---|---|
| A graph and a script run in a second tab, and in a parked scene while their file changed | ✅ `world_setup` tests, `game_client/tests/worlds.rs` in the real editor |
| The same resources in every world; the game's exceptions are listed with a reason | ✅ `world_setup` tests |
| Move, delete, undo, undo; 200 random edits undone and redone, byte for byte, also with Play and Stop between | ✅ `engine/tests/scene_edits.rs` |
| Unsaved with a history of 5, after a direct write, and after undo and redo | ✅ `a_scene_is_saved_only_in_the_state_that_was_saved` |
| Unseen roots, empty parents and lost children are in the file, in order; nobody else gets the child or the camera | ✅ `engine/tests/scene_files.rs`, `scene_edits.rs`, a test of `orbit_camera.rs` |
| Two entities with one id; the same ids from the project, a copy and a pak | ✅ `scene_files.rs`, tests of `read.rs` |
| Newer files are refused and unchanged | ✅ Tests of `read.rs` |
| A Stop that fails loses nothing | ✅ The snapshot: `engine/tests/play_mode.rs`. That the game is paused and its tab stays in front was only read, not run |
| Two materials on a model with three slots | ✅ `an_entity_keeps_its_two_materials_when_the_model_has_three` |
| Every committed scene, loaded and saved twice, is the same file | ✅ `every_committed_scene_comes_back_the_same` |
| The editor by hand on a real GPU | **Not run** |

**Deferred ledger**

- **The Inspector writes directly,** without undo. M18.3.
- **An edit that fails blocks those before it:** if a plugin or a graph removes an object in the editor, undo of an edit of that object
  fails each time, and the older ones are out of reach. The task asked for it, since going on would skip a step.
- **A delete costs objects × selection.** 1,000 selected objects are fine; 10,000 take a good part of a second.
- **The watcher sends no event for replaced sounds and `.anim` files** (CRU-221).
- **A script on which `rustc` itself fails is tried once for each open scene.** It costs time only.

### M18.2 Component schema
**Status:** ✅ **Complete** (2026-12-29), in [#124](https://github.com/nstoilov99/crusty-engine/pull/124) (the description, beside the old code) and [#125](https://github.com/nstoilov99/crusty-engine/pull/125) (everything moves over). Decisions: ADR 0008, 1 to 6.

**Goal:** a component is described once, and everything that reads or writes it uses that.

**What was wrong:** a component stood in five hand-written lists, and a prefab lost one that its list had forgotten
(particles). An unknown component stopped the load, an unknown field was dropped at the next save, and a choice written as a bare name
became the default without a word. To select an object could change it: the Inspector corrected values while it drew them.

**What changed**

- **`crates/schema` and `#[derive(Schema)]`:** a description, a value, and a reader and writer of our own for RON.
- **`ComponentRegistry`:** one line per component, from the engine, `game_shared` and plugins, also those that are off.
- **Scene files, prefabs, copy and paste, undo of a delete and Play** carry a list of components with their values. `ComponentData`, its
  two hand-written directions, the match for prefabs, seven readers and all serde on components are gone.
- **What this build does not know is kept** through load, edits, copies, undo, Play and saves, and the load says what it is.
- **Errors in the text of a file name the place,** by line and column. Those about the whole of it (a newer version, a circle of parents) do not. An entity with the same component twice is refused.
- **To look at an object changes nothing.** A limit applies to an edit, and where the value is used.

**Decisions**

- **A reader for RON of our own,** as `ron::Value` loses the names of choices and the width of numbers, and `ron` 0.8 has no way to keep source text.
- **The registry is passed on, not global,** so a test can have a component of its own.
- **`material_index` is no longer written.** Nothing reads it since M14.4. It is the only difference in the committed scenes when they are saved again.
- **Unknown fields of the scene, an entity, its `Parent` entry or a prefab file are reported and lost,** not kept: decision 5 of the ADR is about components, and nothing writes such fields.

| Acceptance | |
|---|---|
| Every component with random values: after a file, a copy, a delete and undo, Play and Stop | ✅ `component_files.rs`, `any_component_survives_every_edit` |
| Files with each field left out, and each old spelling, as the old code read them | ✅ `component_files.txt`, written by the old code; what differs is in `component_files_changes.txt` |
| Committed scenes and the prefab as before | ✅ `every_committed_scene_comes_back_the_same`, `the_committed_prefab_comes_back_the_same`; compared with the output of the old code: the same bytes but for `material_index` |
| One scene with every kind of unknown part, through all edits | ✅ `what_nobody_knows_survives_every_edit` |
| A component of a plugin that is off, with a reference to an entity | ✅ `a_reference_in_a_component_of_a_plugin_that_is_off_follows_a_copy` |
| A description made while the program runs, which then changes | ✅ `crates/schema/tests/schema.rs` |
| Each field where the registry says | ✅ `every_field_is_where_the_registry_says` |
| `schema` for wasm32, without the engine and hecs | ✅ The gate |
| Reading `greybox.scene`: at most 1.5 times as long | ✅ 0.39 ms, before 0.74 ms |
| Build time of `rust_engine` | 24.5 s, before 24.7 s |
| The editor by hand on a real GPU | **Not run** |

**Deferred ledger**

- **An edit of one field through the registry replaces the component** and with it its runtime state, such as the physics handle. M18.3 needs a way that keeps it.
- **Unknown parts are shown only by the messages of the load.** Details does not list them, and an unknown component cannot be removed there: M18.3.
- **When the first plugin brings a component:** the cook and the editor's cook in the background read scenes with `ComponentRegistry::engine()` and would report it as unknown, and `scripting/runner.rs` falls back to that registry when a world has none.
- **A prefab prints its messages** instead of giving them to the editor's console: M18.4.
- **The materials of a model are still in `MeshRenderer`** as a field that is not described (CRU-226, point 2).
- **References inside an unknown component** still point at the original after a copy: nobody can tell that they are references.
- **Putting back a list with thousands of unknown items is quadratic.** A component's list has a handful.

### M18.3 Inspector and undo from the schema
**Status:** ✅ **Complete** (2026-12-30), in [#128](https://github.com/nstoilov99/crusty-engine/pull/128) (one list and one kind of row), [#130](https://github.com/nstoilov99/crusty-engine/pull/130) (the Inspector and undo), [#139](https://github.com/nstoilov99/crusty-engine/pull/139) (panels cannot write), [#140](https://github.com/nstoilov99/crusty-engine/pull/140) (several objects, Add Component) and [#141](https://github.com/nstoilov99/crusty-engine/pull/141) (the look, values while the game runs). Decision: ADR 0008, 7.

**Goal:** every value can be edited, undone and explained, without code for each component.

**What was wrong:** the Inspector had a function for each component, wrote straight into the world, and none of that could be undone. With several
objects selected an edit changed one of them. Values were cut off in a narrow panel and gone while the game ran.

**What changed**

- **Rows come from the description** and give back an edit: path, value before, value after. They know no scene, so a table can use them, too.
- **One command, `ChangeCommand`,** for every edit, add and remove, on parts of a value. A drag is one entry, and what nobody knows stays.
- **A panel gets a `SceneView`** that cannot write, also one of a plugin, and leaves its edits in `Edits`. A test finds writes past undo in the rest of the editor.
- **Bodies follow the scene** (`PhysicsWorld::follow`), so no edit and no undo has to know of physics.
- **Several objects:** only what somebody sets is new, for all of them as one entry, or for none. Shift and a click takes a range.
- **Add Component** is a list with a search; what the object cannot get comes last, with the reason.
- **The look:** a number is its own slider, with its range as a line; fields fit in the narrowest panel, too; a click on the arrow brings the default back.
- **While the game runs** each value is there as text, and above them what is only in the running game, such as speed and grounded.
- **A click that takes the keyboard from a text field is a step of its own,** so what is typed goes where it belongs before anything else happens.

**Decisions**

- **A picture is no edit.** Whether an object is drawn in the editor, where a preview stands and what the running game made go through `PictureChange`, without undo.
- **What a component needs beyond a row for each field** (notes, rows without effect, what goes along, what cannot be together) is in one file, `component_looks.rs`.
- **Lists and maps that differ between objects have no rows:** their entries do not belong together.
- **Undo gives back what a file had,** also a value outside of its range or two Skies. Limits and rules apply to a new edit only.

| Acceptance | |
|---|---|
| Each field and each component, through the Inspector: one entry; undo and redo give the same bytes | ✅ `each_component_comes_is_edited_and_goes_through_the_panel`, `any_change_of_a_component_can_be_undone`; for two objects `each_row_can_be_edited_for_two_objects` |
| A component of `game_shared` that no file of the editor names | ✅ In the first of these |
| Bodies after edit, remove, undo and redo, with physics on and off | ✅ `the_bodies_are_those_of_the_scene_after_every_edit` |
| 120 frames with each component selected change no byte | ✅ `a_look_at_an_object_is_no_edit` |
| A lint finds writes outside a command | ✅ `engine/tests/scene_writes.rs`; for panels the compiler (`scene_view.rs`, run by the gate's documentation tests) |
| The rows edit a value that is in no scene | ✅ `the_rows_edit_a_value_that_is_in_no_scene` |
| Goldens: filtered, a changed value with its arrow, Add Component, mixed values, narrow, while playing | ✅ Scenarios `inspector` and `inspector_live`. 260 px: `nothing_is_cut_in_a_narrow_panel` |
| The editor by hand on a real GPU | **Not run** |

**Deferred ledger**

- **`RigidBody.mass` does nothing** (CRU-234). It did not before either.
- **Three rare cases** around saving and picking in one frame (CRU-236).
- **A plugin that adds a Sky to two objects in one frame** gets both. The Inspector says which one counts.
- **The Inspector reads each selected object on every frame:** 3 ms for 1000 with four components each.
- **No sound or particle widget of their own.** Out of scope.

### M18.4 Prefabs that stay linked
**Status:** ✅ **Complete** (2026-12-30), in [#143](https://github.com/nstoilov99/crusty-engine/pull/143) (bodies of children), [#146](https://github.com/nstoilov99/crusty-engine/pull/146) (links are read) and [#149](https://github.com/nstoilov99/crusty-engine/pull/149) (they are edited and saved). Decisions: ADR 0008, 8 to 14. Closes CRU-121 and CRU-184.

**Goal:** a scene holds a link to a prefab and what is different about this one.

**What was wrong:** a prefab was one entity, and what was placed was a copy: a change of the prefab reached nothing that was there. Bodies and
colliders of a child stood at its local place, as if it had no parent.

**What changed**

- **A child's body stands where the child is drawn,** in physics and in the server's collision, and what physics moves is written back below its parent.
- **A prefab is a tree,** and a scene or another prefab holds a link to it with a list of overrides. `resolve_links` makes plain entities of that
  for loading, Spawn Prefab, the editor, the collision cook and the package. Their ids are computed, so they are the same everywhere.
- **The root of an instance knows what its prefab had** (`Instance`). A save compares and writes the link and what differs. No edit has to report an override.
- **Undo of an edit on a part puts the override back,** or takes it away, instead of a value: so it gives the prefab's value of today.
- **A prefab file that changes** is in every open scene at once, with what each instance changed, the selection and the history.
- **Add places a link.** Revert and Unlink are commands that wait for their buttons in M18.5.

**Decisions**

- **A package keeps the links** (ADR 0008, 12, changed in #146).
- **Of an instance only the root carries anything,** and a game without the editor has none of it.
- **A changed prefab is seen by the hash of its content,** so several events for one save do the work once, and a file that was only touched does none.
- **A prefab that is half written holds up only its own instances.** They stay as they are until the file is whole again; those of the others are updated. An undo that needs such a file is refused and can be tried again.
- **Nobody loses work to an id that is there twice:** an undo, an update or an Unlink that would make one is refused, and changes nothing.

| Acceptance | |
|---|---|
| Three levels, the outermost wins, one by one taken away; two of one prefab in another keep two sets | ✅ `engine/tests/prefab_links.rs`, `an_instance_inside_takes_over_what_the_outer_one_changed` |
| 100 instances after a first and a second change of the base; an override that has met its value holds; revert and undo; writes past the commands | ✅ `a_changed_prefab_reaches_every_instance_and_each_keeps_its_own`, `what_was_written_past_the_commands_is_an_override_afterwards` |
| A changed list stays; reverted, the base's shows | ✅ `a_list_that_an_instance_changed_stays_as_it_is` |
| Every component at random values, unknown ones too: nothing done is no override | ✅ `an_instance_that_nobody_changed_has_no_override`; through 120 frames, Play, Stop and a parked tab `a_look_at_a_prefab_changes_nothing` |
| The prefab changes in the frame of the save | ✅ `a_save_never_reads_a_prefab`, and in the editor `a_prefab_that_changes_on_disk_changes_in_the_open_scenes` |
| Undo after the base changed, after a part is gone, of a delete across several instances | ✅ `an_undo_gives_what_the_prefab_has_by_then`, `an_undo_goes_on_past_a_part_that_is_gone`, `a_delete_of_several_goes_both_ways_whatever_the_prefab_is`, `a_delete_that_is_refused_has_changed_nothing` |
| Graph values name the right entity in each instance | ✅ `a_graph_value_names_the_right_entity_everywhere` |
| Missing prefab, field, entity: the same file twice, and all is back with it | ✅ `nothing_is_lost_while_a_prefab_is_not_what_it_was` |
| Another shape of the collider; a component that both have | ✅ `a_shape_that_is_another_one_now_leaves_the_override_unused`, `a_component_of_the_instance_alone_stays_its_own` |
| A variant of a variant keeps its ids, also after Unlink and in a pak | ✅ `a_variant_is_unlinked_level_by_level_and_keeps_its_ids`; the pak: `verify --packaged` |
| Edit, take the file away, undo, redo, put it back | ✅ `an_edit_is_kept_while_the_prefab_is_away` |
| While the prefab is missing only the instance's own can change | ✅ `of_an_instance_without_its_prefab_only_its_own_can_change` |
| No prefab in itself, when it is placed, saved or loaded | ✅ `a_prefab_cannot_go_into_itself`, `a_prefab_that_is_a_mistake_is_not_saved`, `prefab_links.rs` |
| Bodies of children, by physics and the server's collision | ✅ Tests of #143 |
| 200 random edits, undone and done again, byte for byte, with changed prefabs between | ✅ `two_hundred_edits_undone_and_done_again_are_the_same_bytes`; 500 more runs once by hand |
| One broken prefab beside a good one | ✅ `a_broken_prefab_does_not_hold_up_the_others`, `an_instance_below_a_broken_one_is_updated` |
| Reading a scene for the cook draws no id (CRU-184) | ✅ `engine/tests/seeded_prefab.rs` |
| Placing, saving and a change on the disk in the real editor | ✅ `game_client/tests/prefabs.rs` |
| The editor by hand on a real GPU | **Not run** |

A scene with 1000 instances of two entities: 3 ms for a save, 12 ms to build all again after the prefab changed (the build that developers run).

**Deferred ledger**

- **Nothing in the editor shows an instance or an override,** and Revert and Unlink have no button. M18.5.
- **An instance waits for a broken one that was added below a part of it.** Both are updated when the file is whole again.
- **A prefab whose root has no Transform:** a whole Transform given to its instance leaves a scale override behind after an undo that comes after a reload. The editor makes no such prefab.
- **A prefab that is away for a moment** costs the selection and the hidden flags of its parts. Their values and overrides stay.
- **A copy made while the prefab is missing** still names parts of the original where no override names them: nothing says then that they are parts.
- **A file that another program writes in two steps** may show an error in the console, and then "Updated".

### M18.5 Editing prefabs
**Status:** ✅ **Complete** (2026-12-30), in [#152](https://github.com/nstoilov99/crusty-engine/pull/152) (see and select), [#153](https://github.com/nstoilov99/crusty-engine/pull/153) (a tab of its own), [#154](https://github.com/nstoilov99/crusty-engine/pull/154) (make and place) and [#155](https://github.com/nstoilov99/crusty-engine/pull/155) (give back). Decisions: ADR 0008, 8 to 14. Closes CRU-216 and CRU-73, and the part of CRU-31 about prefabs.

**Goal:** a prefab is made, placed, changed and given back without leaving the editor.

**What was wrong:** since M18.4 a scene held links, but nothing in the editor said so. A prefab could not be made, opened or dragged in, and Revert and Unlink had no button.

**What changed**

- **Rows say what they are:** the Hierarchy marks an instance, one with changes, an added object and a missing prefab. The Inspector lists the changes of an instance, each with a way back.
- **A click in the picture** takes the outermost instance, and each further click goes one level in.
- **A prefab opens in a tab of its own,** under a light that is not saved, with the commands and the undo of a scene.
- **Create Prefab** puts an instance in the place of the object, and what named a part of it follows. Of an instance it makes a variant. A prefab can be dragged into the picture and the Hierarchy.
- **Apply** gives one change or all to the prefab, in its tab behind the scene. The change waits until that is saved, which the same button does then.
- **The Hierarchy has a full menu** (CRU-73), and a prefab says who uses it before it is renamed or deleted. F frames the whole object.

**Decisions**

- **What a row is gets worked out in each frame** and is held nowhere, so nothing can be out of date.
- **A prefab tab is a scene document whose path is that of a prefab.** There is no second kind of document.
- **Apply is a step of the prefab's history, not of the scene's.** The scene gets one only when the prefab is saved: that ends the override and keeps the redo steps.
- **A change ends when the instance looks the same without it,** and not when two values are equal: one can be inside another.
- **What waits is in no file.** A scene that is closed meanwhile has an ordinary override.
- **The file of Create Prefab stays after an undo,** since other scenes may link to it by then.

| Acceptance | |
|---|---|
| Place three, change one, apply, undo in the prefab's tab, apply again, save both; no override is left and all three show the value | ✅ `game_client/tests/prefabs.rs`, `a_change_is_applied_to_the_prefab_and_reaches_the_others`; a prefab is made in `a_prefab_is_made_in_the_editor_and_dragged_into_the_scene` |
| An applied change that did not last stays an override; two undos and two redos after the save | ✅ `engine/tests/prefab_edits.rs`, `an_applied_change_that_did_not_last_stays_an_override`, `what_ends_an_applied_change_takes_no_redo_away` |
| Apply, save the scene, close the prefab without saving | ✅ `a_change_is_applied_to_the_prefab_and_reaches_the_others`, second half |
| What has no place in the prefab changes nothing else there; an entry of another kind and a field inside an added component keep their values | ✅ `an_unused_change_is_not_applied`, `an_entry_of_another_kind_is_applied_as_one`, `a_change_inside_another_one_keeps_its_value` |
| Apply all with a graph value that names an entity of the scene, and one that names an added child | ✅ `what_no_prefab_can_have_is_not_applied_and_stays` |
| A click takes the root, a second one the child; a renamed prefab is found again | ✅ `clicks_in_the_picture_go_into_an_instance_level_by_level`, `an_instance_of_another_prefab_keeps_what_fits_it` |
| A graph value names a selected child after Create Prefab, undo, redo, save and load | ✅ `a_prefab_is_made_of_an_object_and_an_instance_is_in_its_place` |
| 200 random edits, now with Create Prefab, Revert and Unlink; each back and forth, byte for byte | ✅ `two_hundred_edits_undone_and_done_again_are_the_same_bytes`; Apply at random: `random_changes_are_applied_and_nothing_looks_different` |
| Goldens | ✅ `prefab_instance`, `prefab_tab`, `prefab_make`, `prefab_apply` |
| The editor by hand on a real GPU | **Not run** |

**Deferred ledger**

- **Unparent and a drag in the Hierarchy keep the place relative to the parent,** so the object jumps (CRU-242).
- **A save replaces a file that another program changed while it was open,** without a question, for each kind of document (CRU-243).
- **Nothing shows where a dragged prefab will land** until it is dropped.
- **An undo of Create Prefab leaves the file** and does not say so.
- **Two scenes that wait for one prefab** are not tested in the real editor.
- **Apply cannot take a whole added or removed object.** It is pasted or deleted in the prefab's tab.

### M18.6 Tables as data
**Status:** ✅ **Complete** (2026-12-30), in [#161](https://github.com/nstoilov99/crusty-engine/pull/161) (the format) and [#162](https://github.com/nstoilov99/crusty-engine/pull/162) (the package and the game). Decision: ADR 0008, 15. Closes CRU-122.

**Goal:** the game reads its numbers from a file that everybody can check.

**What changed**

- **`.table` files:** rows of one Rust struct in `game_shared`, each with a key. `content/data/abilities.table` is the first, with the four abilities.
- **One reader, one check, one writer** (`game_shared::table`), the same for the client, the cook, the editor and the server module. A file has all its mistakes at once, each with its line, column, row and field.
- **A hash over what a table means,** pinned in a test: the order of rows, former names and values that are left out make no difference.
- **The cook packs tables,** and stops at one with a mistake. The client says at its start which it read, with the hash.
- **`cargo xtask check-tables`** checks the content folder, and with `--write` brings a file to the form that the editor will save.

**Decisions**

- **A missing value is a mistake,** unlike in a scene, and `range` is a check: a forgotten zero should not reach the game.
- **A table with a mistake can still be shown and saved,** with the wrong value in it. Only one without a mistake has typed rows and a hash.
- **The key of a row is its only identity.** Which ability a key is, and what kind, says the code, since its effects are code.
- **The numbers of the abilities have upper ends,** since the server goes through all cells in the radius of Nova and on the way of a projectile.

| Acceptance | |
|---|---|
| Each kind of mistake gives an error with its place, never a panic | ✅ `game_shared/tests/tables.rs`: `every_mistake_says_where_it_is`, `no_broken_text_is_a_table_and_none_stops_the_program` (every place cut off, and each character changed in ten ways) |
| One pinned hash, also with the rows in another order; another number, name or key gives another | ✅ `the_hash_never_changes`, `the_hash_is_the_same_for_rows_from_anywhere`, `the_hash_is_of_what_a_table_means`, on Linux and Windows. wasm32 compiles it; the module computes it in M18.7 |
| An unknown field stays through two saves with an edit of another one | ✅ `a_save_keeps_what_the_program_does_not_know` |
| The client without networking reads a table of a test project from a pak, away from the checkout | ✅ `game_client/tests/headless.rs`, `a_game_in_a_pak_reads_its_tables`; CI runs it in the default build, and it was run by hand with `--no-default-features --features no-net-defaults` |

**Deferred ledger**

- **Nothing plays by the file yet:** the numbers are in `combat::ABILITIES` too, and a test holds both equal until M18.7.
- **A field that is there under its former and its new name** can be put right only in a text editor, since nothing takes a field away before M18.8.
- **A comment in a table is lost** when it is written, as in a scene.

### M18.7 Abilities from a table
**Status:** ✅ **Complete** (2026-12-31), in [#183](https://github.com/nstoilov99/crusty-engine/pull/183) (the server and the publisher) and [#184](https://github.com/nstoilov99/crusty-engine/pull/184) (the client and the editor). Decisions: ADR 0008, 16 and 17. Closes CRU-217.

**Goal:** a cooldown changes while people play.

**What changed**

- **The numbers of the abilities are rows in the database.** The constants in `game_shared` are gone; what an ability does stays code.
- **`cargo xtask publish-data`** gives a running server the saved table, in one step for everybody, and leaves the module alone. `host`, `publish.ps1` and the checks give it to a new database.
- **Publish Data in the table editor** does the same for the local server. It is off, and says why, while the table is unsaved or has a mistake.
- **The HUD and the keys follow the server.** The slot of an ability that was taken away is empty, and its key does nothing.
- **A cooldown has its start and its end from the server,** so a new number does not move one that runs.

**Decisions**

- **Nobody enters a server without abilities,** as without collision.
- **The client takes the rows as one whole set,** and only if they have the hash that the server names.
- **An ability without a row is taken away from everybody.** The command warns, since it may be a slip.
- **A bolt goes past its caster for its first two ticks,** and no further: it hits who stands near, however fast it is.
- **Protocol 10.** An older database is refused before the module is published; nothing deletes it by itself.

| Acceptance (live tests, by hand, against a local database) | |
|---|---|
| Nova at 3 s: the module's hash stays, two clients see it, the next cast after 3 s and not before | ✅ `a_cooldown_changes_while_people_play`; `collision-check` compares the module's hash; seen in a real client and from the editor's button |
| Publishing twice writes nothing; a stranger and each refused row leave the old ones | ✅ `only_a_new_table_of_the_owner_is_written` |
| A cast, a bolt and a running cooldown end as decision 17 says; an id of another type is refused | ✅ `a_cast_and_a_bolt_end_by_the_newest_numbers`. On the HUD: a running cooldown in a test of `hud.rs`, an ability taken away in `the_abilities_of_the_game` and by hand |
| The answer lost after the change | ✅ `an_answer_that_is_lost`, through a proxy that cuts the connection |
| The module computes the pinned hash of M18.6 | ✅ `only_a_new_table_of_the_owner_is_written` |
| Two zones, one not there | ✅ `cargo xtask zones-check` |
| Two zones with different rows and a bolt that crosses | Goes to M17.4 and M17.6, which bring bolts across a border |
| The client without networking shows a changed table from a pak | ✅ by its line at the start, with rows and hash: this build has no HUD. `a_game_in_a_pak_reads_its_tables`, and by hand |
| `server-gate` within its limits | ✅ All four scenarios with three measured minutes each, on a quiet computer: `move_tick` p95 5.2 ms for uniform-250 and 5.0 ms for hotspot-250, round trip p95 9.0 and 9.6 ms, nobody disconnected. Not the whole gate of M13.4, which takes three runs of ten minutes |

**Deferred ledger**

- **Not run:** `publish.ps1` and `publish-data --server` against a server elsewhere.
- **Publish Data has no picture,** as the only button of its row, until the owner picks one.
- **CI has no SpacetimeDB,** so the live tests run by hand: `cargo xtask collision-check` and `zones-check`.

### M18.8 The table editor
**Status:** ✅ **Complete** (2026-12-30), in [#163](https://github.com/nstoilov99/crusty-engine/pull/163) (an open table) and [#164](https://github.com/nstoilov99/crusty-engine/pull/164) (the grid). Closes CRU-218.

**Goal:** game data is edited in a grid, by people who do not write Rust.

**What changed**

- **A `.table` opens as a tab:** a grid above the details of the selected row, with sort, filter, undo, new rows and duplicates.
- **CSV out and in.** An import is checked as a whole, shows what is wrong and which rows would go, and is one undo step.
- **A file that another program changes** is never taken over unsaved work, an open cell or somebody who types.
- **A data asset** (one row) opens without the grid.

**Decisions**

- **An edit belongs to a key and a field,** never to a place in the grid.
- **Rows keep their order while the pointer is down or a cell is open:** the click that ends an edit lands on the row that it was meant for.
- **A table with a mistake can be saved.** The editor says that the game will not take it.

| Acceptance | |
|---|---|
| CSV gives back the same table, also with commas, quotes, line breaks and any `f32` | ✅ `engine/src/engine/editor/table_editor_tests.rs` |
| An edit lands in its row after a sort, a filter and a scroll | ✅ scenario `table_samples` |
| A mistake in a CSV changes nothing, and a shorter file names the rows that would go | ✅ `table_editor_tests.rs`, `an_import_names_every_row_that_goes` |
| Goldens: the grid with details, the middle of 10,000 rows, a data asset | ✅ scenarios `table_editor`, `table_samples` |

**Deferred ledger**

- **Tables have the picture of a list,** and Export the arrow up, until the owner picks an icon.
- **No blocks of cells** can be copied; CSV covers that.

### M18.9 Sculpting
**Status:** ✅ **Complete** (2026-12-31), in [#185](https://github.com/nstoilov99/crusty-engine/pull/185) (the brush), [#186](https://github.com/nstoilov99/crusty-engine/pull/186) (ground that changes while it is drawn), [#187](https://github.com/nstoilov99/crusty-engine/pull/187) (play on it), [#188](https://github.com/nstoilov99/crusty-engine/pull/188) (files that are saved together), [#189](https://github.com/nstoilov99/crusty-engine/pull/189) (the scene has the ground) and [#190](https://github.com/nstoilov99/crusty-engine/pull/190) (the tool). Decisions: ADR 0007. Closes CRU-123.

**Goal:** hills are made with the mouse.

**What changed**

- **Sculpt Ground,** a button of the viewport, makes the left mouse button a brush: Raise, Lower, Smooth and Flatten, with radius, falloff and strength in the Inspector and on `[` and `]`.
- **The ground follows the brush,** with its coarser levels, its skirts and its neighbours.
- **A stroke is one undo step.** Unsaved ground belongs to the scene: it stays behind another tab, during Play and after a crash.
- **Play walks on the ground of now,** saved or not. Before, a physics body fell through the terrain.
- **A save writes the ground and the scene together,** all or nothing, also if the editor dies in the middle.
- **The generators leave a sculpted world alone,** unless `--force` is given.

**Decisions**

- **The brush goes on while the button is held still,** as in Unreal. One constant turns that off (`AGAIN_AFTER`).
- **The mouse is on the ground as it was when the button went down,** or a growing hill would pull the brush towards the camera.
- **Two circles and no lines on the ground:** the radius, and where the falloff begins.
- **An undo leaves out the heights that another program has changed since.**
- **Play As Client and Listen Server wait for a save:** the server has the ground of the files.

| Acceptance | |
|---|---|
| A stroke given by its places, over a corner of four sectors and in the negative half; a replay with the mouse | ✅ `a_stroke_over_a_corner_leaves_no_crack_and_an_undo_gives_the_bytes_back`, `a_stroke_gives_the_same_bits_everywhere`; scenario `ground_sculpt` |
| After a stroke and its undo: meshes, errors and skirts of a fresh load | ✅ `after_a_stroke_the_gpu_has_what_it_would_have_of_these_heights` |
| Exactly the cells with a changed height are cooked | ✅ `a_stroke_cooks_exactly_the_cells_that_it_names` |
| Sculpt, fly away, switch tabs, play, stop, save; the player stands on it | ✅ In parts: `a_hill_is_made_undone_and_saved_with_the_mouse`, `unsaved_ground_comes_back_and_is_saved_with_its_scene`, `a_world_that_is_taken_down_keeps_its_new_heights`, `a_character_runs_over_the_hills_of_a_streamed_world` |
| Stopped at each step of a save: all old or all new | ✅ `a_save_that_is_cut_short_is_ended_or_was_none`, `both_files_of_an_edge_are_saved` |
| A brush of 50 m on the 8 km world under 8 ms at p99 | ✅ On the owner's RTX 5080, 2027-01-01, three runs of a stroke of 310 frames: p99 6.04, 6.01 and 5.78 ms, no frame over 6.8 ms. An undo and a redo: at most 7.4 ms. The longest single wait in a frame of the stroke was 4.7 ms, in the streaming step, with 0.3 ms of computing |
| Goldens: the mode with circle and panel, before and after a stroke | ✅ `tests/visual/golden/ground_sculpt` |

**Deferred ledger**

- **Two open scenes on the same ground:** only one can have unsaved ground. The other refuses the brush, and Undo of a stroke, until that is saved.
- **Objects stay where they are** when the ground under them moves.
- **lavapipe stopped once with a broken heap** before the first frame, and never again in 143 runs (CRU-255).

### M18.10 Painting the ground
**Status:** ✅ **Complete** (2026-12-31), in [#194](https://github.com/nstoilov99/crusty-engine/pull/194) (files and brush), [#196](https://github.com/nstoilov99/crusty-engine/pull/196) (drawing and loading) and [#198](https://github.com/nstoilov99/crusty-engine/pull/198) (the paint mode). Closes CRU-219.

**Goal:** grass, rock and path blend on one ground.

**What changed**

- **Paint, beside Sculpt in the Landscape mode:** up to four materials in a list, and the tools Paint, Erase and Smooth with the same radius, falloff and strength.
- **The materials blend near and far.** Their weights are files of their own beside the heights, one for each metre, so painting cooks no collision and a world without paint costs nothing.
- **A stroke is one undo step,** and so is a material that is added, replaced or given another size. Unsaved paint stays with the scene, as unsaved ground does.
- **`big-world --painted`** paints every sector of the big world, and `fly --headless --painted` compares it with the plain one.

**Decisions**

- **The first material is where nothing is painted.** A world without a list has that of its heights, and gets its list with the first save.
- **The weights near the camera go by distance alone,** apart from the cells: no mesh waits for them.
- **All sectors of a change show in one frame,** or a line would run between two of them.
- **What somebody else saved meanwhile is taken over** before a save, sector by sector. Other materials on disk stop the save, for the weights would mean something else.

| Acceptance | |
|---|---|
| A scripted stroke over a corner of four sectors gives its golden weights, and undo the bytes back | ✅ `game_shared/src/painting.rs`; `a_stroke_is_one_step_that_is_undone_and_saved_with_the_scene` |
| No collision is cooked | ✅ `a_stroke_cooks_exactly_the_cells_that_it_names`: with the files of a painted sector saved, the cook has nothing to write |
| Goldens: a painted ground near and far, without a line at sectors or where the far mesh starts | ✅ scenarios `painted_world`, `painted_world_near`; the paint mode in `ground_paint` |
| No indirect call more, and at most 100 MiB of GPU memory, in every frame of the headless flight | ✅ `fly --headless --painted`: 535 frames, no call more, at most 80 MB |
| On the RTX 5080 within the limits of `fly` | ✅ `cargo xtask fly --painted`, 2027-01-01: within them in 136,821 frames. Streaming on the main thread 0.21 ms at p99, 0.38 ms in the worst frame. The PC's screen was probably locked during the flight; the count of frames is within 4% of M16.16's with the screen on (141,973), so presentation was not held back |

**Deferred ledger**

- **A material cannot be taken out of the list** or moved in it, other than by undo.
- **A brush of 300 m takes 30 to 46 ms** each time that it comes down, on the busy build machine. At 50 m it is about 1 ms.
- **A sector whose finest weights are not there yet is less sharp than its neighbour.** It shows for a moment after a jump of the camera, and stays only where a file is broken.

### M18.11 Selecting and sorting
**Status:** ✅ **Complete** (2026-12-30), in [#165](https://github.com/nstoilov99/crusty-engine/pull/165) (the rows in view), [#166](https://github.com/nstoilov99/crusty-engine/pull/166) (box and gizmo) and [#167](https://github.com/nstoilov99/crusty-engine/pull/167) (folders, hide and lock). Closes CRU-124, CRU-49, CRU-78, CRU-80 and CRU-195.

**Goal:** a scene with a thousand entities stays easy to handle.

**What changed**

- **Ctrl+Alt and drag draws a box** that selects, and one gizmo moves, turns and scales all that is selected, as one undo step.
- **Folders in the outliner, and a lock beside the eye.** All three are saved with the scene, undone, and kept by Play and Stop.
- **Several rows move in one drag,** also into a folder.
- **The outliner lays out only the rows in view.** A search opens the way to what it finds, and says when that is nothing.
- **Flat objects can be clicked,** and the gizmo of a child is where the child is.

**Decisions**

- **A box takes what is in it as a whole,** or it would always take the floor. An instance of a prefab is one thing.
- **What is for the editor only is a list of ids in the file** (`editor`), so parts of an instance can be in it. A package does not have it, and Play shows what the package shows.
- **Folders are for what is at the top of the tree.** They are not selected: a click opens one.
- **A click goes past what is locked,** to what is behind it. That holds during Play, too.
- **A scale is along an object's own axes,** whatever the setting for the axes says, as in Unreal.

| Acceptance | |
|---|---|
| By box and by range, 20 entities moved and undone: the same bytes | ✅ scenario `select_many`; `engine/tests/scene_edits.rs`, `a_drag_of_twenty_is_undone_at_once_to_the_same_bytes` |
| Folders, eye and lock survive save, load, Play and Stop, and are not in the package | ✅ scenario `outliner_folders`; `scene_edits.rs`, `the_file_has_it_and_a_package_does_not` |
| With 5,000 entities exactly the rows in view are laid out | ✅ `engine/src/engine/editor/hierarchy_crusty_tests.rs` |
| Goldens: a box in mid-drag, folders with both columns, a range | ✅ scenarios `select_many`, `outliner_folders` |

**Deferred ledger**

- **Keys for hide and show, Move to Folder in the menu, scrolling while a row is dragged:** CRU-245.

### M18.12 Finding and explaining
**Status:** ✅ **Complete** (2026-12-30), in [#168](https://github.com/nstoilov99/crusty-engine/pull/168) (autosave), [#169](https://github.com/nstoilov99/crusty-engine/pull/169) (palette), [#170](https://github.com/nstoilov99/crusty-engine/pull/170) (snapping, chips) and [#171](https://github.com/nstoilov99/crusty-engine/pull/171) (F1). Closes CRU-125, CRU-36, CRU-59, CRU-71 and CRU-75.

**Goal:** whatever one looks for is a few letters away, and explains itself.

**What changed**

- **Copies of all unsaved work every few minutes,** offered after a crash.
- **The command palette finds commands, entities and assets,** and says why something cannot be done now.
- **Snapping in metres,** with a number of one's own; types as chips in the content browser, and a toolbar that wraps.
- **F1 on a component or a field opens its help,** made from the doc comments. All of them were written anew for users.

**Decisions**

- **A copy is never written over a file,** and restoring one makes unsaved changes. The user decides when the file changes.
- **The palette matches the beginnings of words,** not letters anywhere: fewer rows, and none by chance.
- **What only a programmer needs is in a `//` comment.** The doc comment of a component is the text that users read.

| Acceptance | |
|---|---|
| A replay finds an entity, an asset and a command, and opens each | ✅ scenario `command_palette` |
| Goldens: results, chips on, the snapping menu, an F1 page | ✅ scenarios `command_palette`, `asset_filter`, `snapping`, `component_help` |
| 20,000 names searched in under 5 ms for each letter (owner's PC) | ✅ 2027-01-01: 1.2 ms for the slowest letter in three runs; 0.8 ms on the build machine |
| Killed with unsaved work of each kind, the editor offers it, and the files are untouched | ✅ `game_client/tests/autosave.rs` |

**Deferred ledger**

- **Commands that only the menus have, marked letters, keys in the dialogs:** CRU-249.
- **Fields of components that nothing reads:** CRU-248.
- **A start scene that cannot be read:** CRU-247.

### M18.13 The whole gate
**Status:** ✅ **Complete** (2026-12-31), in [#200](https://github.com/nstoilov99/crusty-engine/pull/200). Closes CRU-220 and CRU-143.

**Goal:** the demo runs, and nothing was forgotten.

**What changed**

- **The demo is one replay with a game server:** `cargo xtask verify --server`. A light is changed, one lamp of a prefab gets its own
  brightness, Nova gets another cooldown, all is saved, and Publish Data gives it to the server.
- **A scene loses nothing any more that this build does not know,** also beside the components: at the scene, an
  entity, its parent, a folder, an override. So far only what was inside a component stayed.
- **The Transform can be removed.** What does nothing without a place goes with it, as one step of undo.
- **Tests for parts of the editor that nothing opened:** comments, the sheet of keys and the menus in the graph editor, renaming in the content browser, a plugin that others need.

**Decisions**

- **`verify` leaves out what needs a server,** because CI has no SpacetimeDB. `server-gate` begins with it.
- **Remove takes along what does nothing without the component,** and names it. It refuses only the place of an instance's root, for that belongs to the instance.
- **A file that a save could not write back is refused:** an unknown field whose key is no name, and an instance with `components`.

**The gate of M18, line by line**

| Gate | What proves it |
|---|---|
| Every component round-trips through the schema | `engine/tests/component_files.rs`: `any_value_is_the_same_after_a_file` for each of the registry, `an_entity_with_all_components_is_saved_as_with_each_alone` against the list from before |
| An edit, an add and a remove of each is one entry that restores identical bytes | `inspector_crusty.rs`: `each_component_comes_is_edited_and_goes_through_the_panel`, with the text of the whole scene; `scene_edits.rs`: `any_change_of_a_component_can_be_undone` |
| A component of `game_shared` is in Add Component without a change to the editor | The same panel test, which goes through what `game_shared::components::register` has and through a type that only the test knows |
| Prefabs nest three deep; the base updates 100 instances, which keep their overrides | `prefab_edits.rs`: `a_hundred_instances_of_three_prefabs_follow_the_innermost`, in an open scene, a parked tab and a closed scene; on the built editor `game_client/tests/prefabs.rs` |
| 10,000 rows: only the visible ones are laid out | `table_editor_crusty_tests.rs`: `only_the_rows_in_view_are_laid_out`, by their keys, at both ends and in the middle; `only_the_rows_that_cross_the_body_are_built` in `crusty-gui`; scenario `table_samples` |
| CSV out and in is lossless | `table_editor_tests.rs`: `a_table_is_the_same_bytes_after_csv`; `a_table_with_an_unknown_field_says_why_it_has_no_csv` |
| Publishing what is there already does nothing | `cargo xtask collision-check`: `only_a_new_table_of_the_owner_is_written` |
| A cooldown changes without a publish of the module | Scenario `data_demo`: the row changed, the hash of the module did not. `collision-check`: `a_cooldown_changes_while_people_play`, and no client loses its connection |
| A stroke matches its golden heightfield, and undo restores the bytes | `game_shared/src/sculpt.rs` and `painting.rs`, with the hashes of the files; `an_undo_of_what_was_saved_brings_the_files_back` in `game_client/tests/sculpting.rs` and `painting.rs` |
| Only the touched cells are cooked | `crates/cook/tests/collision.rs`: `a_stroke_cooks_exactly_the_cells_that_it_names` |
| Each surface has a golden | `inspector`, `inspector_live` (Details), `asset_filter` (content browser), `outliner_folders`, `viewport_view`, `document_tabs`, `prefab_instance`, `prefab_tab`, `prefab_make`, `prefab_apply`, `table_editor`, `table_samples`, `ground_sculpt`, `ground_paint`, `command_palette`, `component_help` |
| Nothing in a file is lost by opening and saving it | `engine/tests/scene_files.rs`: `what_nobody_knows_stays_in_the_file`, all committed scenes and prefabs; `prefab_edits.rs`: `what_nobody_knows_stays_beside_an_instance_and_in_a_prefab`; `game_shared/tests/tables.rs`: `a_save_keeps_what_the_program_does_not_know` |
| The demo, with a golden at each step | Scenario `data_demo` |

**Deferred ledger**

- **On the owner's RTX 5080:** the brush at 50 m (M18.9), painted ground in `fly` (M18.10) and a letter in the palette (M18.12) were left open (CRU-258). ✅ Measured 2027-01-01, in those tables, at `974d2338`: `main` after [#200](https://github.com/nstoilov99/crusty-engine/pull/200) with the timing code of branch `m18-9-measure`, which is not merged. That branch holds the stroke as a replay (`measure/brush.replay.ron`) and the scripts that sum the times of its frames (`measure/summary.ps1`, `measure/steps.ps1`).
- **What the demo showed in the editor,** such as the hierarchy's dot on the wrong row: CRU-257.
- **Ctrl+C leaves the server of a check running:** CRU-259.
- **A value of the wrong kind in the scene's `editor` part** (a folder without a name, for example) is left out with a message, and not kept.
- **No test opens** a plugin's panel in the gate, the Animation Player in the Inspector, or the questions about the fields of an event: `docs/KNOWLEDGE.md`, Replay Gotchas.

---

## M20: Hearth, global illumination
The goal, the gate and what its words mean: `ROADMAP.md` ▸ M20.

### M20.1 The reference, and what is measured
**Status:** ✅ **Complete** (2027-01-01), in [#222](https://github.com/nstoilov99/crusty-engine/pull/222). CRU-264.

**Goal:** the right light is known before anything tries to match it. No pixel changed.

**What there is now**

- **`crates/light_trace`:** a tree over triangles with colours, and a path tracer for a sky, a sun and lamps.
- **`engine/src/engine/world/still.rs`:** what stands still and is drawn, as such triangles, for a whole scene and for cells of a streamed world.
- **A texture's mean colour** is in its cooked file (`CTEX` version 2, pak version 5). Every texture is cooked again once.
- **Three test scenes** in `tests/visual/project`: `closed_rooms`, `window_room` and `houses`.
- **`light_at_points.comp`**, a test shader that gives the sun's shadow and the indirect light at any points, by the lighting pass's own functions. It was `shadow_probe.comp`.
- **The village:** `cargo xtask big-world --village`, 1,053 houses in the middle of the big world.
- **`cargo xtask bench village closed_room`.**

**Decisions**

- **The tracer knows nothing of the engine.** The sky is a function of a direction, and a lamp one of a place, so the engine's own are used and not copies of them.
- **Light does not get through the edge between two triangles.** Both work out their common edge in the same way, in `f64`. So "no light" in a closed room is exactly 0, and not a little.
- **The tracer gives the irradiance over π,** which is the unit of `ambient_above`: what a white surface sends.
- **The sky of the reference is that of the game's ambient light,** with the extra light at night and the colour of sunny ground below the horizon. With the bare sky M20 would be held to another picture than today's.
- **The colour of metal counts as none,** as the lighting pass has it for the sun and the lamps. So the reference leaves out what metal mirrors into a room. Today's indirect light is not so: it lights
  metal like paint, until M20.4.
- **Scenes of the bench without a baseline are only measured by name,** so that `bench --check` keeps working until the owner's PC has measured them.

**Acceptance**

| Line | Result |
|---|---|
| The known answers within 0.5% | Proven by tests: `a_plane_under_an_even_sky_gets_all_of_it`, and five times the first light in a closed ball with an albedo of 0.8 |
| The tree finds what going through every triangle finds | Proven by a test with 100,000 seeded rays, 43,909 of them hits; CI runs it on Linux and on Windows |
| The test shader gives today's two colours | Proven on lavapipe, `the_frame_gives_todays_two_colors_at_any_point`, to 0.00001 |
| No light in the closed room, some through a hole | Proven by `no_light_gets_into_a_closed_room_and_through_a_window_some_does`: exactly 0 in all three rooms; 6 to 21% of the outside's light behind the window |
| What the sun's shadow lets in is written down | `docs/KNOWLEDGE.md` ▸ Light Reference Gotchas |
| A prop without collision is in, a collider without a mesh is not | Proven by tests in `still.rs` and in `tools/big_world/src/still_tests.rs`, in a painted streamed world |

**Found on the way**

- **Today's shadow lets sun into a closed room** once the camera is 30 m away. From 100 m it comes to 11% of the light outside on average at half past five. M20 does not change it (approved with the plan).
- **`ambient_above` is up to 8% darker than the sky it is made from,** for it adds up 36 directions, and these miss some of the glow around the sun. Done with M20.4.

**Deferred ledger**

- **The baselines of the two new bench scenes:** with M20.7, when the lighting pass has its final form. Then `by_name` goes. M20.2 measured them once.
- **`still::read` keeps the editor's save waiting** until it has read everything, also the textures. Only tests call it. Before M20.5 uses it beside an editor, it has to let go earlier.
- **Lamps reach the reference without a falloff of the engine's own:** no test scene has one before M20.7.

### M20.2 Spike: where a probe's light comes from
**Status:** ✅ **Complete** (2027-01-01), in [#224](https://github.com/nstoilov99/crusty-engine/pull/224). CRU-265.

**Goal:** the choice is made by numbers, before anything is built on it.

**What there is now:** [ADR 0009](../adr/0009-hearth-indirect-light.md), with the choice, what else was tried and the numbers, and the later tasks rewritten after it. The code is thrown away; it stays on the branch `m20-2-measure`.

**Decisions:** a probe is captured once, when its cell loads, and lit again and again. The sun at a captured place is traced on the CPU, as the shadow map let up to 120% of the light outside into a closed room.

**Acceptance**

| Line | Result |
|---|---|
| A table with time, memory, bytes, the time of a cell and the error at five hours for each candidate | In the ADR. What is worked out and not measured is marked |
| The chosen one holds time, memory, indoors and outdoors, with 0.35 ms and 30 MB kept free | 0.68 ms of 1.65 on the RTX 5080 with the pool full to 90%, 0.71 worked out for a full one; 164 MB of 226, worked out; closed rooms 0.000% of 2%, with the probes that the camera has at 0, 30 and 100 m and with the edge between two densities in the room; outdoors within 1.5% of 10%, with 95.5% of the points or more within 25% of the mean |

**Found on the way**

- **The room with a window** does not hold the line of M20.6 and M20.7. What holds instead the owner has said on 2027-01-02: `ROADMAP.md` ▸ M20.
- **The capture is 15 times too slow** for the plan, which had 1 s for a cell near the camera. M20.5 has the new numbers, 2 s and three threads.

### M20.3 The surface's own normal
**Status:** ✅ **Complete** (2027-01-01), in [#226](https://github.com/nstoilov99/crusty-engine/pull/226). CRU-266, CRU-159.

**Goal:** a normal map shades a surface, and does not shadow it.

**What there is now:** the G-buffer's first target has two normals, the one with the normal map and the surface's own (`normals.glsl`). Light is reflected by the first. The sun's shadow and ambient occlusion go by the second, and so will the probes.

**Decisions**

- **Each normal is a place on an unfolded octahedron,** as two half floats. So the target keeps its size. The other way, a plane from the depth of the pixels beside, is wrong at edges.
- **The debug view `normal` shows the first,** as before.

**Acceptance**

| Line | Result |
|---|---|
| A map tilted by 30° on a flat floor with a box: shadow and ambient occlusion within 1 of 255, and other light | Proven by `a_normal_map_changes_no_shadow` on lavapipe, for four ways to tilt: shadow off by 0.3, occlusion by 0. With the old normal it fails, by 80 and by 42 |
| Scenes without normal maps keep their goldens, up to the tolerance | Accepted by the owner (2027-01-01): 13 pictures differ more, in up to 0.56% of their pixels and by at most 21 of 255. The flat default normal map tilted every surface by 0.3°, which shadow and occlusion no longer see. The others differ by rounding |

**Deferred ledger**

- **The time of the two passes** on the RTX 5080: measured with M20.4, see there.

### M20.4 The sky as a light
**Status:** ✅ **Complete** (2027-01-01), in [#226](https://github.com/nstoilov99/crusty-engine/pull/226). CRU-267.

**Goal:** metal and gloss show the sky, and every surface gets the sky's light by what it faces.

**What there is now:** after the sky itself, compute adds it up into a table of 24 by 32 directions: one layer for white surfaces, five for what is mirrored at a roughness of 1/5 to 1 (`sky_light.comp`).
The lighting pass reads it (`sky_light.glsl`), with a formula for how much a surface mirrors (`indirect_light.glsl`). Without a `Sky` the two colours stay, for what is mirrored too. Metal gets no diffuse light any more, and particles get the sky's mean.

**Decisions**

- **A table in a buffer and not a picture with steps.** It goes into the frame's own descriptor set, as the lighting pass has all four that Vulkan guarantees. It takes 72 KB for each frame in flight.
- **The white surfaces' layer adds up cells** that are small where the sky changes fast. 256 directions spread evenly were 6% off at a low sun.
- **The share that is mirrored is fitted to our own surface model,** for metal and for paint. The published formulas are for another model, and off by up to 12%.
- **The metal factor of a material counts without a texture,** and is 0 where a `.matinst` leaves it out. Until now such a material was drawn as paint.

**Acceptance**

| Line | Result |
|---|---|
| What is mirrored is within 5% of the mean of a sum of 10,000 samples | On average, yes: at most 4.1% for white metal and 4.8% for black paint, at five values of roughness and three hours. Nine of ten places are within 11%. One place is off by 70%: a smooth surface that mirrors the edge of the horizon at half past five. The owner accepted this (2027-01-01). Proven on lavapipe by `surfaces_send_the_sum_over_the_suns_surface_model` |
| Diffuse light within 2% of such a sum, for six directions | Proven by `a_white_surface_gets_the_sum_over_the_sky`, for nine hours, and with the sun straight above |
| Light from above as before, within 5% | Accepted by the owner (2027-01-01): 4.4% brighter at noon, 6% at 9:00, 8 to 11% at 7:00 and 17:30, the same at night. The old sum was too dark by as much; the new one is within 2% of the exact one |
| Goldens change once, with a word for each reason | Together with M20.3: 397 pictures in 99 folders of `tests/visual/golden`. What is lit by a sky has its colour by direction; metal mirrors instead of being lit like paint; gloss and flat angles mirror the sky, without one the two colours; the light from above is a little brighter; the table takes 369 KB |

**Deferred ledger**

- **Metal and gloss indoors show the sky** until M20.6 knows what hides it.
- **It costs 0.26 ms on the RTX 5080,** with M20.3: 0.017 for the table and 0.25 in the lighting pass (measured with M20.2; 0.15 was planned). The owner accepted it for now (2027-01-01). M20.6 makes the table pictures that the GPU filters; until the baseline is taken anew with M20.7, `bench --check` reports the lighting pass as slower.
- **At night metal is brighter than the sky it mirrors,** as all surfaces get extra light at night. It goes with the nights themselves, if the owner wants other ones.

### M20.5 Probes: where they are, and what they see
**Status:** ✅ **Complete** (2027-01-01), in [#230](https://github.com/nstoilov99/crusty-engine/pull/230). CRU-268.

**Goal:** a cell gives its probes, and each one what it sees.

**What there is now:** `crates/hearth`, without the engine: where the probes of a cell stand, what each sees in 64 directions, how much of that the sun reaches, and which probes see the same place. Nothing is drawn with it yet.

**Decisions**

- **A tree of our own, four boxes and four triangles at a time.** It gives 4 to 5 million rays each second on one thread, the spike's 0.9. A crate from elsewhere would have to give the same bits on both systems, and be watertight.
- **Each cell has its own trees, and a small one goes over those around.** So a cell that comes or goes changes no other one.
- **A probe belongs to the cell that it stands in,** and no cell knows how dense its neighbours are. At its first two sides the probes are always 1 m apart around what is built, as the cell before may need them. That is 10% more probes in the village.
- **A ray says which probes see a captured place,** and not the planes of the spike, which let a room that is turned leak. It costs 0.3 s more for a cell near the camera.
- **How high something is built comes from its triangles,** cut to each square metre, and not from rays. So a thin wall is never missed.
- **Ground, what is built and props are told apart.** Probes need to know what the ground is: a box that is buried under it is not.

**Acceptance**

| Line | Result |
|---|---|
| The same bytes in any order, on Linux and Windows | Proven by tests: twelve cells in order and by all threads, and the hashes of those, of a cell of the village and of one of the flight, which CI compares on both systems |
| What a probe keeps is what going through every triangle gives | Proven by `a_probe_keeps_what_is_there`, in all five fixtures. Of some probes, spread over all: 512 directions each in the village and the flight, and more where there are fewer triangles. Every one takes hours |
| No probe in the closed rooms sees the sky | Proven for all three rooms and at every distance between probes |
| A cell of the flight in 0.1 s, one of the village in 0.35 s and 2 s, and the sun at most twice that | Measured on one thread of the build server: 0.05 s, 0.25 s and 1.28 s until it shows; the sun 0.04 s, 0.33 s and 1.76 s |
| The hits of the exact tree for 100,000 rays in each fixture, and watertight | Proven: each one that is another goes through an edge or where two surfaces cross. Some 140,000 rays to edges and corners of the ground all meet it, and 400,000 to the line between two cells |
| The flight has at most 40,000 probes, and the village fits | 29,521, and 211,747 of 262,144. The rule is tested with 131,072 and 65,536 |

**Deferred ledger**

- **A mesh that is not closed keeps the probes inside of it.** They see only backs and give no light. If that makes dark spots, M20.6 can leave them out by what they see.
- **Probes around what is built fill its whole height.** So they grow with the volume: a hall 20 m high over a whole cell has 79,000 near the camera, and one of 2 × 2 cells leaves most of the world 4 m apart. Houses and closed blocks are fine. Wider probes in the empty middle of a hall would do it; no content needs them yet.
- **Something closed that floats without any ground below,** as a platform in space, has its own top as the ground. Its sides and its bottom have no probes, and the sky's light as before.
- **Over flat ground there are two layers of probes and not three,** as in the spike that the numbers are from: the third is at the ground or under it. The plan's text said three above. One more would give the flight 40,400.
- **A scene without a streamed world of more than some 400 cells** has more probes than the pool, even 4 m apart. There the farthest cells get none, and the sky's light as before. The plan said "never none", which holds for every streamed world.
- **`still::read` still keeps the editor's save waiting** until it has read everything (from M20.1). Only tests call it. For M20.6, which calls it first.

---

## ✅ Validation Milestone: Single-Player Vertical Slice
**Status:** 🔀 Replaced by the **Networked Co-op Slice** milestone at the end of the Multiplayer Foundation phase (see Phase M).
**Duration:** ~2-3 days (focused effort)

**What you'll build:**
A small but fully playable scene that exercises all major systems together. Not a shipping game — a functional proof that everything composes correctly.

**Must exercise:**
- Scene loading (Task 43)
- Physics (existing)
- Skeletal animation with animation graph (Tasks 30, 41)
- Audio with spatial sound (Task 31)
- Particles (Task 38)
- Visual scripting — at least one scripted interaction (Task 45)
- Materials (existing PBR + Task 39 instances)
- In-game UI — health bar, simple menu (Task 55)
- Save/load — save game state, reload, verify consistency (Task 42)
- Navigation with behavior trees — one NPC that patrols and reacts (Tasks 56, 57)

**Why now:**
- Proves the single-player runtime is solid before adding multiplayer complexity
- Exposes integration gaps between systems that unit tests don't catch
- Validates the engine can ship a real experience, not just individual tech demos
- Fix every gap this vertical slice exposes before moving to threading and networking

---

---

### Task 59: Networking Foundation (SpacetimeDB)
**Status:** ⛔ Superseded by the Multiplayer Foundation phase (Tasks M0–M8), which expands this single task into a full arc with a spike gate. Kept below for reference.
**Duration:** ~2-3 weeks
**Prerequisites:** Task 34 (crate boundaries), ~~Task 58~~

**What you'll build:**
- `game_server_stdb` crate: SpacetimeDB module using `game_shared` types from Task 34
- SpacetimeDB reducers for authoritative game actions (move, attack, interact, spawn, despawn)
- Generated Rust client bindings from server module schema
- Client-side prediction using shared validation rules from `game_shared` (movement feels instant, server corrects if wrong)
- Entity replication using EntityGuid: server spawns entity → client receives and spawns matching entity with same GUID
- Transform synchronization with interpolation and snapshot buffers (smooth remote entity movement)
- Connection management: connect, disconnect, reconnect, timeout handling
- Simple test scene: two players moving in a shared world, seeing each other in real time
- Node realm metadata validation: `server_safe` and `shared` nodes validated at graph compile time — `client`-only nodes flagged if used in authoritative graphs

**What you'll learn:**
- Client-server game architecture (authoritative server model)
- SpacetimeDB module development (Rust WASM modules for server logic)
- Entity replication patterns (what to replicate, what to predict, what to interpolate)
- Client-side prediction and server reconciliation (rollback on misprediction)
- Network serialization and bandwidth management
- Latency compensation techniques

**Why now:**
- `game_shared` crate (Task 34) provides shared types and validation rules — server and client speak the same language
- EntityGuid (Task 24) provides persistent entity identity for replication
- Visual scripting issues commands through the command interface (Task 34) — networking is transparent to graphs
- Hardest feature in the roadmap — benefits from maximum engine stability and maturity
- Placed last among features so all systems are proven before adding network complexity

**Architecture:**
```
engine/              → Rendering, ECS, physics, audio, editor
game_shared/         → Types, commands, rules, validation (used by both)
game_client/         → Client gameplay, prediction, presentation
game_server_stdb/    → SpacetimeDB module: reducers, tables, subscriptions
```

**Technologies:**
- SpacetimeDB Rust SDK (server module + client bindings)
- `game_shared` crate for cross-boundary types
- Existing EntityGuid system for entity identity

---

---
