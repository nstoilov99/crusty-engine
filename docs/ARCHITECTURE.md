# Rust Game Engine - Architecture

## Overview

This is a 3D game engine built with Rust using Vulkano (Vulkan bindings), hecs ECS, egui for the editor UI, and Rapier 3D for physics. The engine follows a modular architecture with clear separation between subsystems.

## High-Level Architecture

```
┌─────────────────────────────────────────────────────────────────────┐
│                          Application Layer                           │
│  ┌─────────────┐  ┌─────────────┐  ┌─────────────┐  ┌─────────────┐ │
│  │   Editor    │  │    Scene    │  │   Assets    │  │   Input     │ │
│  │   Panels    │  │  Management │  │   Browser   │  │   Manager   │ │
│  └──────┬──────┘  └──────┬──────┘  └──────┬──────┘  └──────┬──────┘ │
└─────────┼────────────────┼────────────────┼────────────────┼────────┘
          │                │                │                │
┌─────────┼────────────────┼────────────────┼────────────────┼────────┐
│         ▼                ▼                ▼                ▼         │
│                        Engine Core                                   │
│  ┌─────────────┐  ┌─────────────┐  ┌─────────────┐  ┌─────────────┐ │
│  │     ECS     │  │  Rendering  │  │   Physics   │  │    GUI      │ │
│  │   (hecs)    │  │  (Vulkano)  │  │  (Rapier)   │  │   (egui)    │ │
│  └──────┬──────┘  └──────┬──────┘  └──────┬──────┘  └──────┬──────┘ │
└─────────┼────────────────┼────────────────┼────────────────┼────────┘
          │                │                │                │
┌─────────┼────────────────┼────────────────┼────────────────┼────────┐
│         ▼                ▼                ▼                ▼         │
│                      Platform Layer                                  │
│  ┌─────────────────────────────────────────────────────────────────┐ │
│  │                 Vulkan Context (vulkano)                        │ │
│  │          Device, Swapchain, Command Buffers, Sync               │ │
│  └─────────────────────────────────────────────────────────────────┘ │
│  ┌─────────────────────────────────────────────────────────────────┐ │
│  │                    Window (winit)                               │ │
│  └─────────────────────────────────────────────────────────────────┘ │
└─────────────────────────────────────────────────────────────────────┘
```

## Module Structure

```
src/engine/
├── core/           # Vulkan initialization and management
│   ├── vulkan_context.rs  # VulkanContext - instance, validation layer
│   ├── device_caps.rs     # Required features, and DeviceCaps: what the device offers
│   ├── physical_device.rs # Picks the GPU; the error says what each one lacks
│   ├── logical_device.rs  # LogicalDeviceContext - device and queue
│   └── swapchain.rs       # Swapchain management and recreation
│
├── rendering/      # All rendering pipelines
│   ├── common.rs       # Shared rendering utilities, Renderer trait
│   ├── graph/          # Render graph (frame graph) system
│   │   ├── render_graph.rs   # RenderGraph: topological sort, culling, execution
│   │   ├── pass_node.rs      # PassNode, PassBuilder, PassContext
│   │   └── resource.rs       # ResourceId, ResourceDesc, ResourceTable
│   └── 3d/             # 3D deferred rendering
│       ├── deferred.rs     # G-buffer and deferred pipeline
│       ├── light.rs        # Light types and calculations
│       ├── material.rs     # All materials in one descriptor set
│       ├── mesh.rs         # Mesh primitives (cube, plane)
│       ├── mesh_manager.rs # Mesh slots, by index
│       ├── geometry_pool.rs  # Hands out ranges of the shared vertex and index blocks
│       ├── geometry_store.rs # The blocks on the GPU, and the upload queue
│       ├── gpu_cull.rs     # Compute passes: which instances a view sees, at which level, and its draws
│       ├── vertex.rs       # Vertex3D, the mesh vertex format
│       ├── shadow.rs       # The sun's shadow map and its cascades
│       └── shadow_mesh.rs  # Coarse triangles of skinned meshes, for the outer cascades
│
├── ecs/            # Entity Component System
│   ├── components.rs   # Core components (Transform, MeshRenderer, etc.)
│   ├── hierarchy.rs    # Parent-child relationships, world transforms
│   └── systems.rs      # System trait and scheduler
│
├── editor/         # Editor UI and tools
│   ├── panels/         # Editor panels (hierarchy, inspector, console)
│   ├── viewport/       # 3D viewport rendering and interaction
│   ├── gizmos/         # Transform gizmos
│   └── asset_browser/  # Asset management UI
│
├── physics/        # Rapier 3D integration
│   ├── mod.rs          # PhysicsWorld, sync with ECS
│   └── components.rs   # RigidBody, Collider, Velocity
│
├── assets/         # Asset loading and management
│   ├── mod.rs          # Asset loading functions
│   ├── texture.rs      # Pictures, cooked for the GPU
│   └── gltf.rs         # GLTF/GLB model loading
│
├── gui/            # egui-Vulkano integration
│   ├── mod.rs          # EguiVulkanoIntegration
│   └── renderer.rs     # egui render pass
│
├── camera/         # Camera systems
│   ├── mod.rs          # The view matrix
│   ├── camera_3d.rs
│   └── screen.rs       # World position to pixel
│
├── input/          # Input handling
│   ├── input_file.rs   # content/input/default.input: actions and what is bound to them
│   └── mod.rs          # InputManager, key/mouse state
│
├── math/           # Math utilities
│   ├── frustum.rs      # Frustum culling
│   ├── axes.rs         # The engine's axes, and the way into them
│   └── exact_rot.rs    # Rotation formulas for `Transform`s (not glam's)
│
└── utils/          # General utilities
    └── game_loop.rs    # Fixed timestep game loop
```

## Rendering Pipeline

### Deferred Rendering

The engine uses a deferred rendering pipeline for efficient multi-light scenes:

```
┌──────────────┐     ┌──────────────┐     ┌──────────────┐
│  G-Buffer    │     │   Lighting   │     │   Compose    │
│    Pass      │────▶│    Pass      │────▶│    Pass      │
└──────────────┘     └──────────────┘     └──────────────┘
      │                    │                    │
      ▼                    ▼                    ▼
┌──────────────┐     ┌──────────────┐     ┌──────────────┐
│ - Albedo     │     │ - Directional│     │ - Tone map   │
│ - Normal     │     │ - Point      │     │ - Gamma      │
│ - Emissive   │     │ - Ambient    │     │ - FXAA       │
│ - Material   │     │ - Shadows    │     │              │
│ - Velocity   │     │              │     │              │
└──────────────┘     └──────────────┘     └──────────────┘
```

### Render Frame Flow

The deferred renderer uses a **render graph** (`engine/src/engine/rendering/graph/`) to determine pass execution order. Each frame, a local `RenderGraph` is built:

1. Passes declare resource dependencies (read/write/modify)
2. The graph topologically sorts passes based on these dependencies
3. Dead passes (writing resources nobody reads, not marked as output) are culled
4. `compiled_order()` drives command recording in the correct order

```
1. Begin Frame
   └── Acquire swapchain image

2. Build Render Graph
   ├── Declare virtual resources (gbuffer textures, target)
   ├── Register passes with dependencies:
   │   ├── geometry: writes gbuffer (normal, albedo, material, emissive, velocity, reversed depth)
   │   ├── still_depth (anti-aliased, with grid, outline or debug lines): the meshes' depth
   │   │   once more without the jitter, which those three read
   │   ├── light_clusters (with point or spot lights): writes which lights reach what
   │   ├── sky (with a `Sky`): writes the sky's colour by direction, and its light on surfaces
   │   ├── lighting: reads gbuffer, light clusters and sky, writes the HDR picture
   │   ├── composite: reads the HDR picture, writes target
   │   │   (or debug_view: reads gbuffer, writes target)
   │   ├── grid (optional): reads depth, modifies target
   │   ├── outline_mask and outline (with something selected in the editor): mark what the
   │   │   selected objects cover, whole and where they are seen, and draw a line around it
   │   └── debug_draw (optional): reads depth, modifies target
   ├── Mark target as output
   └── Compile (topological sort + culling)

3. Cull on the GPU (outside graph, `3d/gpu_cull.rs`)
   └── For the camera and each shadow cascade: the instances it sees, and its draws

4. Execute Passes (in graph-determined order)
   ├── Shadow Pass → Shadow map, once for each cascade
   ├── Geometry Pass → G-Buffer
   ├── Lighting Pass → HDR picture (not with a debug view)
   ├── Composite Pass, or Debug View Pass → Target image
   ├── Grid Pass (if visible) → Overlay on target
   ├── Outline Mask and Outline Pass (if something is outlined) → Overlay on target
   └── Debug Draw Pass (if lines exist) → Overlay on target

5. GUI Pass (outside graph)
   ├── crusty-gui rendering
   └── Overlay on top of scene

6. End Frame
   └── Present swapchain image
```

The graph supports transient resources (pooled textures reused across frames) for future passes that need temporary render targets.

## ECS Architecture

### Custom ECS (wrapping hecs)

The engine uses a **custom ECS architecture** that wraps hecs for entity/component storage while adding Resources, Events, Commands, ChangeTicks, and Staged Scheduling on top.

Entity IDs use `hecs::Entity` directly (no custom allocator). Component storage is entirely hecs. Our custom layers sit alongside.

```
┌─────────────────────────────────────────────────────────────┐
│                    Custom ECS Layer (GameWorld)              │
├─────────────────────────────────────────────────────────────┤
│  Resources      │  Events          │  Schedule              │
│  ├── Time       │  ├── EntitySpawned    ├── First          │
│  └── EditorState│  ├── EntityDeleted    ├── PreUpdate      │
│                 │  ├── SelectionChanged ├── Update         │
│  ChangeTicks    │  └── PlayModeChanged  ├── PostUpdate     │
│  ├── added map  │                       └── Last           │
│  └── changed map│  CommandBuffer (in GameWorld only)       │
│                 │  ├── Spawn / Despawn                     │
│                 │  └── Insert / Remove                     │
├─────────────────────────────────────────────────────────────┤
│                    hecs Layer (wrapped)                      │
│  ├── Entity archetype storage (hecs::Entity IDs)            │
│  ├── Component queries                                       │
│  └── Iteration                                               │
└─────────────────────────────────────────────────────────────┘
```

```rust
// Components are plain data structs
pub struct Transform {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

// A system gets the world shared: it changes components in place, and queues
// what adds or removes entities and components
fn movement_system(world: &hecs::World, resources: &mut Resources, commands: &mut CommandBuffer) {
    let delta = resources.get::<Time>().map(|t| t.scaled_delta()).unwrap_or(0.0);

    for (id, (transform, velocity)) in world.query::<(&mut Transform, &Velocity)>().iter() {
        transform.position += velocity.linear * delta;
        commands.mark_transform_dirty(id);
    }
}

// Registered to a stage, with what it touches and when it runs
schedule.add_system_described_with_criteria(
    FunctionSystem::new("movement", movement_system),
    Stage::Update,
    SystemDescriptor::new("movement")
        .structural() // it queues commands
        .reads_resource::<Time>()
        .reads::<Velocity>()
        .writes::<Transform>()
        .writes::<TransformDirty>(),
    RunIfPlaying, // Only runs during play mode
);
```

A system registered without a descriptor counts as touching everything.

One system's turn (`run_system` in `ecs/schedule.rs`):

1. `prepare(&World, …)`, empty for most systems. Its commands are applied.
2. `run(&World, …)`. Its commands are applied, so the next system sees them.

`prepare` is for a system that creates what it works on in the same frame: the
script runner, the animation graph and foot placement arm there. A `custom`
command is a closure over `&mut World` and `&mut Resources`, because spawning
a prefab also registers its physics bodies.

A system that queues commands says so with `SystemDescriptor::structural()`;
debug builds stop when one with a descriptor does not. The flag is no
conflict, since commands never run beside another system. What others can see
of them is still declared as a write. A system that the hosts register keeps
its stage and its descriptor in `stage()` and `descriptor()`, used by both
hosts and by the test that validates their schedule; a plugin's system has
them where the plugin registers it.

### Core Components

| Component | Purpose |
|-----------|---------|
| `Transform` | Position, rotation, scale in Z-up space |
| `Parent` | Entity parent reference |
| `Children` | List of child entities |
| `Name` | Human-readable entity name |
| `MeshRenderer` | Mesh and material indices |
| `Camera` | Camera parameters (FOV, near, far) |
| `DirectionalLight` | Sun-like light |
| `PointLight` | Local light source |
| `SpotLight` | Cone of light along the entity's forward axis |
| `Sky` | Sky and time of day, one for a scene |
| `RigidBody` | Physics body |
| `Collider` | Physics collision shape |

### Hierarchy System

Parent-child relationships with cached world transforms:

```
┌─────────────┐
│   Parent    │  Transform: (5, 0, 0)
│   Entity    │  WorldTransform: (5, 0, 0)
└──────┬──────┘
       │
       ▼
┌─────────────┐
│   Child     │  Transform: (2, 0, 0)  ← Local offset
│   Entity    │  WorldTransform: (7, 0, 0)  ← Parent + Local
└─────────────┘
```

## Coordinate System

- **X** = Forward (Red)
- **Y** = Right (Green)
- **Z** = Up (Blue)

Every part of the engine uses these axes: game logic, physics, animation, meshes
in memory, `FramePacket` and shaders. They are left-handed (`docs/KNOWLEDGE.md` ▸
These Axes Are Left-Handed). Axes change in two places only:

- **When a model loads.** glTF is Y-up, OBJ is taken as Y-up unless the import says
  otherwise, and ufbx turns every FBX Y-up. `load_model` then turns
  vertices, skeleton and clips once, with `Model::change_basis`. `.mesh` and
  `.anim` files hold the game's axes from version 3 on; older ones are converted
  the same way.
- **In the view matrix.** `camera::view_matrix` goes from the world to view space
  (X right, Y up, Z towards the viewer), which the projection expects.

Rapier has no up axis of its own: gravity is `(0, 0, -9.81)` and capsules are
`capsule_z`.

## Editor Architecture

### Panel System

Panels are tabs in a crusty-gui dock tree (`DockNode` splits/leaves, persisted as
`editor_layout_crusty.ron` by `dock_crusty::CrustyDockLayout`). Documents (scene viewports,
graphs, curves, blend spaces, meshes, tables, and the tabs of assets below) share one **document strip** leaf, whose tabs
are a row across the window, below the menus and the play controls (`DockArea::strip`);
everything else is a side panel. The dock keeps one tree per **layout profile** (`LayoutProfile`:
`Scene`, `AnimGraph`, `ScriptGraph`, `BlendSpace`, `Curve`, `Mesh`, `Table`) and swaps the surrounding
panels when the focused document's kind changes — Unreal-style asset editors inside the main window. Each
profile remembers its own splits and panels, and the layout chosen for it in the menu at the right
end of the menu bar (`ReadyLayout`, or one the user saved); gotchas in `docs/KNOWLEDGE.md` ▸ Layout profiles.

```
Scene (default)                          AnimGraph (default)
┌─────────────────────────────────────┐  ┌──────────────────────────────────────┐
│ menus, play controls, search        │  │ menus, play controls, search         │
│ document tabs                       │  │ document tabs                        │
├──────────┬───────────────┬──────────┤  ├─────────┬────────────────┬───────────┤
│Hierarchy │  documents    │Inspector │  │Variables│   documents    │  Preview  │
│   17%    │  (viewports…) │   23%    │  │   18%   │   (graphs…)    │           │
├──────────┴───────────────┴──────────┤  │         ├────────────────┼───────────┤
│     Assets | Console | Profiler     │  │         │Assets | Console│  Details  │
└─────────────────────────────────────┘  └─────────┴────────────────┴───────────┘
```

`ScriptGraph` is Variables 18% | documents 62% | Details 20% (Details alone on the
right); `BlendSpace`, `Curve`, `Mesh` (also for the tabs of assets) and `Table` are documents over Assets | Console (those
tabs embed their own details/preview). Beside a graph or an asset the bottom panel starts hidden.
In a window of 1200 to 1700 px the side panels of a ready layout have widths in pixels, and each
panel of the bottom dock has its own height (`dock_sizes`); a layout from an older file keeps its own.

### Asset tabs

A material, a texture, a sound and an animation clip open as documents that need no other panel:
a picture at the left, details at the right.

| What | Where |
|---|---|
| The kinds, and which file opens as which | `AssetDocKind` (`editor/secondary_kind.rs`); `SecondaryWindowKind::Asset(kind)` for saving and closing |
| State, undo, save, the text of a recovery copy | `AssetDocument` (`editor/asset_docs/mod.rs`) over `MaterialDoc`, `TextureDoc`, `SoundDoc` and `ClipDoc`. Textures and sounds are only looked at: they are never unsaved |
| Drawing | `asset_doc_panel`, and one `*_crusty.rs` for each kind. `DocumentFrame` (`editor/document_frame.rs`) has the header, the hints and the column of details |
| Open tabs, GPU pictures, sound, files changed from outside | `AssetDocs` (`game_client/src/app/asset_docs.rs`), by kind and path |
| Recovery, questions about unsaved work | `app/autosave.rs`, `app/unsaved.rs` in the client |

The id of a tab is `AssetDocKind::prefix()`, a colon and the path below the content folder, as in
`material:materials/rock.material`. It is in the saved layout, so a prefix never changes. These
tabs have no layout profile of their own: they use `Mesh`.

### Graph side panels

Three dock panels are keyed to the **focused graph document** (`App::focused_document`, not the
dock focus, so clicking another panel never loses the graph):

- **Details** (`graph_dock_panels_crusty::graph_details_panel`) — the selection's properties,
  drawn from the same `config_rows` / inline-widget helpers as the canvas bands, so edits go
  through the same `GraphEdit::SetProperty` path and undo identically.
- **Variables** (`graph_variables_panel`) — the in-tab variables strip drawn docked; strip and
  panel share one state (widget ids are salted per surface).
- **Anim Preview** (`anim_preview_crusty::anim_preview_panel` over
  `anim_graph_preview::AnimGraphPreview`) — compiles the focused anim graph and runs the real
  `AnimMachine` + `evaluate_pose` on its own skeleton instance, parameters driven by the graph's
  preview strip; mirrors a bound ECS runtime read-only when one exists.

The Anim Preview panel and the blend space tab share one **skinned preview pane**
(`anim_preview_crusty::skinned_preview_pane`: `MeshPreviewRenderer` target, orbit, Play/Pause,
state chip); the host records both through `record_skinned_preview` in `app.rs`.

### Viewport Interaction

1. **Camera Controls** (Unreal-style)
   - RMB + WASD: Fly camera
   - Alt + LMB: Orbit around focus
   - Ctrl + Alt + LMB: Draw a box that selects, the camera stays
   - Alt + MMB: Pan
   - Scroll: Zoom / adjust speed

2. **Selection**
   - LMB click: Select the entity drawn there (`viewport/pick.rs`, on the CPU:
     the triangles the GPU draws, skinned ones in their pose); next to
     everything, nothing. The Hierarchy opens and scrolls to it
   - Ctrl + click: Add to the selection, or take out of it

3. **Transform Gizmos**
   - W: Translate mode
   - E: Rotate mode
   - R: Scale mode
   - Q: Toggle local/world space

4. **What is shown**
   - View menu on the picture: lit or wireframe, grid, gizmos, collision
   - Compass: click an axis to look along it, again for the opposite side
   - F11: the view fills the window, and back

## Physics Integration

Rapier 3D integration with automatic ECS synchronization:

```
┌──────────────┐     ┌──────────────┐     ┌──────────────┐
│     ECS      │────▶│   Physics    │────▶│     ECS      │
│  Transform   │     │   Simulate   │     │  Transform   │
│   (input)    │     │              │     │  (updated)   │
└──────────────┘     └──────────────┘     └──────────────┘
```

### Sync Flow

1. **Pre-physics**: Rapier bodies get the places of their entities in the world (`WorldPlace`)
2. **Simulate**: Rapier steps the physics world
3. **Post-physics**: Entities get the places of their bodies, a child as seen from its parent

## Asset Pipeline

```
┌─────────────┐     ┌─────────────┐     ┌─────────────┐
│  Raw Asset  │────▶│   Loader    │────▶│  GPU Asset  │
│  (.gltf,    │     │             │     │  (buffers,  │
│   .png)     │     │             │     │   textures) │
└─────────────┘     └─────────────┘     └─────────────┘
```

### Where files are read from

`asset_source` reads the game's files by their path below `content/`, from that
folder or from the `game.pak` of a packaged game, and every loader that runs in
the game goes through it (`AssetFiles` where a test or the editor may name
another folder). The path of the folder itself is only given out with the feature
`asset-disk`, which the editor and the tools turn on and the game does not, so a
loader that asks for it does not compile there. Because a build of the whole
workspace turns the feature on for all, the gate lints `game_client` alone.

`game.pak` (`assets/pak.rs`) is one file with a table at its end. The table stays
in memory; an entry is read when asked for, through one open file that all
threads share, and checked against its hash then, not when the pak is opened. A
path is found in it whatever its case, as on Windows. Entries begin at multiples
of 16 bytes.

What the editor saves as RON (scenes, prefabs, materials, graphs, curves, blend spaces, world
files, import settings) is binary in the pak, and so are the manifests of collision and `project.ron`: MessagePack with the names of the fields, behind a header with
its version and kind, written and read through the same serde types
(`crates/content_format`). A scene, a prefab or a table is the tree of its text instead
(`assets/packed_tree.rs`), so the descriptions of their types read both forms. What this engine
does not know in a scene or prefab is there too, and does nothing; of a table the cook leaves it out and says so. The path of a file stays, also one that ends in
`.ron`. Every reader takes both forms and tells them apart by the header.
`cook/src/binary.rs` has the list of kinds; `project.ron`, and the import settings of a source, are
made binary where the cook writes them.

### Imports

A model's source is the asset. A scene names `models/Duck.glb`, a graph names a clip in
a source, `Defeated.fbx#Walk`, and `assets::import::read` gives the `.mesh` or `.anim`
bytes for either. With `asset-disk` it runs the import rule, whose results are in
`.cache/import/` beside `content/`; Git ignores that folder and it can be deleted at any
time. The pak holds the results, as `models/Duck.glb.mesh` and `Defeated.fbx#Walk.anim`,
and no source, so the game has no reader for FBX, glTF or OBJ. A `.mesh` or `.anim`
without a source is a file like any other.

`<source>.import` is what people decided: the import settings, the material of each
part of the mesh, and the name and the markers of each clip. A clip is found again in
a changed source by its name there and, if several have that name, by its length and
keys. The editor records the clips that are new in a source. One that is gone is an
error where it is asked for, in the Console and for a package, and never another clip;
the mesh and the other clips stay. Markers go into the `.anim`.
Materials do not go into the `.mesh`, because collision is cooked from it: the game
reads them from the `.import` file, of which the pak has the materials alone.

The editor looks at all sources in the background when it starts, when the list of
assets changes, and when a file changes that an import read (`app/background.rs`). It
compares the hash of what was made with the one from before. A model that is another
takes the place of the old one, on the GPU too, once it is read, so one that cannot be
read changes nothing. Clips are let go of, and read again by who needs them; scenes in
other tabs are not left out. A headless run has no file watcher; Reimport in the asset
browser works there too.

`crates/cook` makes what the game reads of what people edit, for now a scene's
collision (`collision`, a rule with its results in `.cache/cook/`). The engine does not
depend on it: `game_client` runs it when a scene is opened, and tells `asset_source`
where the files are (`use_made`), so the engine reads them as `collision/<scene>/…`. They are in
memory, for the whole process and until it ends. `AssetFiles::game` sees them from every
thread; `AssetFiles::in_folder` gives what is on the disk. A
model counts by the mesh that is imported from it.

It also makes a package: the client built without the editor, and a pak with the scene
the game starts with, what that names (`used`), and what the files it names name in
turn. A name is any text that is the path of a content file. What only code names is
listed in `always_packed` of `project.ron`. The pak has a
`project.ron` too, with what the game reads of the project's: gravity and the physics
time step (`PhysicsSettings`). The pak is a rule as well (`content`), so a package
without a change makes nothing again.
`cargo xtask package <scene>…` runs it as a program, and the editor's Build Game
gets it from `game_client` as a `Packager`, since the engine does not depend on
it. It writes to the output folder alone. `cargo xtask verify --packaged` packages
the game and compares it with the goldens from an empty folder, and a headless run
that reads a file the pak does not have fails and names it.

`crates/rules` keeps files that are made from other files. A rule reads its inputs
through `Work`, which notes them, and runs again only when one of them or the rule
is another. One process at a time works on a job, and every output is checked
against its hash when it is read, so a cache that was deleted, cut off or damaged
costs time and nothing else. It knows nothing of assets and needs no engine.

### Textures

A picture in the content folder is what people edit, and the GPU reads what is cooked of
it (`assets/texture/`): every mip level down to one texel, in compressed blocks. What the
texture holds follows from the slot of the material that names it
(`MaterialDefinition::textures`), and a picture in two kinds of slots is cooked twice:

| Slot | Holds | Form | Levels are |
|------|-------|------|------------|
| albedo | `Color` | BC7, sRGB | averages of light, not of bytes |
| normal | `Normal` | BC5, x and y; the shader works out z | averages of directions |
| metal and roughness, occlusion | `Data` | BC7, or BC4 if the picture is grey | averages |

- **The rule** (`texture/rule.rs`) keeps its results in `.cache/import`. Its bytes are the
  same on Linux and Windows, which a test holds against hashes. A new version of the
  compressor, `texture-compressor`, needs a new version of the rule.
- **The editor** in its window shows a picture as it is at once, cooks it on threads of
  its own and then shows that (`TextureManager::finished`). A picture that changes stays as
  it was until the new one is cooked. A game from the folder and a headless run wait for the
  cook instead, so what they draw does not depend on time.
- **A pak** has `<picture>#color`, `#normal` or `#data` in the place of the picture
  (`replace_textures`). One that no material in the pak names is a colour.
- **Uploads** wait in `TextureUploads` until the render thread submits them before the
  next frame, as meshes do, and nobody waits for the GPU.

### Supported Formats

| Type | Formats | Loader |
|------|---------|--------|
| Models | GLTF, GLB, FBX, OBJ | `import::read` |
| Textures | PNG, JPG, TGA, BMP | `TextureManager::load` |
| Scenes | RON | `serde` + custom |

## Serialization

Scenes are saved as RON (Rusty Object Notation):

```ron
(
    version: 1,
    name: "Main",
    entities: [
        (
            name: "Cube",
            guid: Some("33333333-3333-4333-8333-333333333333"),
            components: [
                (
                    type: "Transform",
                    position: (0.0, 0.0, 0.0),
                    rotation: (0.0, 0.0, 0.0, 1.0),
                    scale: (1.0, 1.0, 1.0),
                ),
                (
                    type: "Parent",
                    parent_name: "Room",
                    parent_guid: Some("44444444-4444-4444-8444-444444444444"),
                ),
            ],
        ),
    ],
)
```

### Component Schema (M18.2)

A component is described once, and everything that reads or writes it uses that (ADR 0008).

```
#[derive(Schema)]        ComponentRegistry              SceneFile, Prefab, copies, undo of a
struct ──> Type ───────> key, Type, offsets,   <──────  delete, Play: a list of (key, Value)
           Data: to_value read, insert, remove                      │
                 from_value       │                            Node / Writer
                                  ▼                                 │
                     component + KeptData on the entity          RON text
```

| Part | Where | Notes |
|---|---|---|
| Description | `crates/schema`, `describe.rs` | `Type` with its `Field`s and `Kind`s: keys and former keys, unit, range, group, help. Data, so a program can also make one while it runs |
| Value | `value.rs` | The tree that all of them carry. `Value::Raw` is source text that this build does not know |
| Text | `node.rs`, `write.rs` | A reader and writer of our own for RON: the same text as before, but it keeps the names of choices, widths of numbers and unknown parts. Errors have line and column |
| Macro | `crates/schema_macros` | `#[derive(Schema)]`; its marks are listed in `lib.rs` |
| Registry | `engine/src/engine/ecs/registry.rs` | The engine's components, those of `game_shared::components::register` and of `EnginePlugin::components`, also of plugins that are off. A type that cannot be one stops the program at the start. A resource of every world, `Arc<ComponentRegistry>`. A tool or test takes `ComponentRegistry::engine()` |
| What is not known | `KeptData` in `registry.rs` | A component beside the others with the unknown parts of its components, and whole ones: those that nobody knows, and those whose type refused the value. `ComponentRegistry::read` puts them back in place |

`crates/schema` knows neither the engine nor hecs and builds for wasm32; the gate checks both.

**What Claw (M21) uses of it.** The description has the Rust path of a type and the name and Rust type of
each field, so `claw` can write Rust that reads a component's field directly. Where that field lies in the running
program is `Schema::offsets`, which holds for one build only and is why `Schema` is an `unsafe trait`.

**How a script's fields will join it.** Not built yet: `ClawScript` has only the script and whether it is on. The plan is
that the `[Edit]` fields of a script become a `Type` made when the script loads, and that their values are a map by field name inside
`ClawScript`, saved, copied and undone by the same code as every other component. After a reload `Type::read` brings the old values to the
new description: what fits stays, a new field has its default, and what no longer fits is kept until the field is back. The
variables of a graph already work like this, so copy them: `GraphRunner::values` is such a map, and
`editor/object_values_crusty.rs` makes the `Type` from the variables of the graph and draws the values with `Rows` and `only_set`, so that
a field that nobody set shows the default of the graph and is in no file.

### Tables (M18.6)

A `.table` file has rows of one Rust struct, each with a key: the numbers of the game (ADR 0008, decision 15). `game_shared::table`
reads, checks, writes and hashes them, the same for the client, the server module, the cook and the editor.

| Part | Notes |
|---|---|
| `TableRow` | The struct of a row, with `#[derive(Schema)]`, where its file is, and a check of all rows for what the descriptions of the fields cannot say. `table::types()` lists all tables |
| `Table` | What a file has, with all its mistakes at once, each with its line and column. A wrong value and an unknown field stay in it and are written back, so the editor can show one that is not right yet |
| `CheckedTable` | One without a mistake. Only it has typed rows and the hash |
| The hash | Over the values of the known fields, sorted, each number by its bits. So the order of the rows, former names and values that are left out make no difference, and a client can tell whether a server has the same numbers |
| `assets::tables` | Reads a table of the content folder or the pak. The pak has it without unknown fields |

**A new table** is a struct with `#[derive(Schema)]` and `TableRow`, and one line in `table::types()`. The editor, the cook, `check-tables` and the
CSV take it from there. What to know first:

- A row is flat: numbers, texts, `bool`, choices whose cases have no fields, and an `Option` of one of these. A list, a
  nested struct or a reference to a scene's object stops the program at its start. Something with parts is two tables, whose rows name each other by key,
  and `TableRow::check` looks only at the rows of its own.
- A key has only a to z, 0 to 9 and `_`. It is what other files and code hold, so nothing renames it for them.
- `VERSION` goes up only when an older program would misread the new files. A new field needs no new version: it has
  `#[schema(missing = …)]`, or is written into the files.
- No table but the abilities reaches a server. Another one needs its own server table, reducer and hash, like `ability`.

The client says at its start which tables it read, with the number of rows and the hash. `cargo xtask check-tables` does so for the content
folder, with every mistake; `--write` also brings a file that was edited by hand to the form that the editor writes.

**The abilities on a server** (M18.7, ADR 0008, decisions 16 and 17). The server does not read the file. It has a public table
`ability`, whose rows only `publish_abilities` writes, a reducer for the owner of the database. It gets the text of the file and
checks it with the same code as everybody (`combat::Abilities::read`). All rows and their hash in `config` change in one step, or nothing does.

```
abilities.table ──> fill_world (AbilityFile) ──> publish_abilities ──> ability, config.abilities_hash ──> SpacetimeNetClient::abilities
                      host, publish.ps1, publish-data    checks again           cast, end of a cast, hit            one whole set, by its hash
```

If the server's answer is lost, the publisher connects again and compares the hash. What an ability does is code, by its id
(`combat::ABILITIES`), and never changes.

A key of the client is one of four slots (`net.rs`), and the row says which ability is in it (`Abilities::in_slot`). The HUD
(`hud.rs`) draws the slots from the same rows. A cooldown is drawn from its own row, which has its start and its end, so a new
number in the table does not move one that runs. **Publish to Server** in the table editor starts `cargo xtask publish-data`
(`local_server::publish_data_command`) in a thread, and the Console gets what it said.

**The table editor** (M18.8, `engine/src/engine/editor/`) opens a `.table` as a document tab:

| Part | Notes |
|---|---|
| `table_editor` | `TableEditorState`: the rows with undo, which of them the grid shows, the marked and the open cell, and the file. It draws nothing, and knows a cell by the key of its row and its field, never by a place in the grid |
| `table_editor_crusty` | Draws the grid, the details of the marked row (the rows of the Inspector, `rows`), and the dialogs. Its keys and clicks call the state |
| `table_csv` | A table as CSV and back, checked as a whole. The cells of the grid have the same texts |
| `table_samples` | Two tables for tests and pictures: `--sample-tables` (`docs/FLAGS.md`) |

A file that another program wrote is taken over, as a step that can be undone, if nobody has unsaved work or types; otherwise the tab asks.
A row type with `TableRow::IS_ASSET` is a **data asset**: its file has exactly one row, and the tab shows only the details.

**Copies of unsaved work** (M18.12): `editor/autosave.rs` has the folder `.autosave/`, in which each running editor locks a folder of
its own, so what nobody locks is what a crash left. `game_client/src/app/autosave.rs` says what is unsaved, writes it every few
minutes and opens it again.

### Links to Prefabs (M18.4)

A prefab file holds a tree of entities, each with an id. An entity of a scene or of a prefab can be a **link** instead:
the path of a prefab, its own name, parent and place, and a list of overrides (ADR 0008, decisions 8 to 14).

```
SceneFile (links) ──> resolve_links (scene/links.rs) ──> plain EntityData ──> world, collision cook, Spawn Prefab
                        reads each prefab once, through the reader it is given
```

Resolving goes from data to data and knows no world. The innermost prefab comes first, and then the overrides of each
link around it, so the outermost one counts. Of one link, that on a whole component comes before those on
what is in it, in whatever order the file has them. An entity of an instance has an id computed from the instance's and
its own in the prefab (`Uuid::new_v5`, one step for each instance around it): the same in every program, and
nothing is drawn for it. `at` of an override is the path of those ids from the link down.

A package keeps the links, and the game resolves them as the editor does. Its build tries that with every scene and
prefab (`check_links`, `crates/cook/src/binary.rs`), and one that is missing or in a circle stops it. A resolve makes at
most a million entities, those that are taken out again too, from prefabs at most 64 deep.

#### In the editor

The world has plain entities, and nothing in it is marked when it is edited. The root of each instance carries an
`Instance` (`scene/instance.rs`): its link, the instance as the prefab has it (`Base`), and the hash of each file that it was made
of. It is a component, so parked tabs, Play and a delete need nothing of their own, and it is in no file. A game without the editor has none.

```
prefab files ──resolve──> world + Instance ──compare with Base──> link with overrides ──> scene file, copies, undo, Play
```

| Part | Where | Notes |
|---|---|---|
| Compare | `Instance::compare`, `Walk` in `instance.rs` | The world against `Base`, one override for each field. Everything that leaves the world goes through `Walk`: parts are not written, a copied part is a plain entity, a copied root is a link |
| Edit a part | `editor/instances.rs`, `ListEdit` | The world is changed as for any object, then that part is compared. What undo holds is what the list of overrides had for each field, not the value: so it gives the prefab's value of today, also once the part or the prefab is gone |
| Delete, Revert, Unlink | `DeleteCommand`, `RevertCommand`, `UnlinkCommand` | A deleted part is an override, and what the scene had added below it goes and comes with it. The other two build the instance again from its link, as undo of a delete does. All that one command does to instances is worked out before the first of them changes, so one that is refused, such as while a prefab in it cannot be read, has changed nothing |
| A prefab changes on disk | `update_instances` | In every open scene that does not play, also in parked tabs; one that plays does so after Stop. Each instance whose files have another hash is written as a link and read again. No undo step, and the scene is as saved as before. Instances of a prefab that is there and cannot be read, or closes a circle, stay as they are, and so does one that such an instance was added to; of one that is not there, only the root is left until it is back |
| Say what is what | `Role` in `editor/instance_look.rs` | Drawn from the world in each frame, held nowhere: a part, an instance, added to one, how many changes, what is wrong. The Hierarchy has at most one mark for it: trouble before a change before added |
| Click in the picture | `clicked` in `instance_look.rs` | First the outermost instance, then one level further in with each click, and other clicks stay on the level that was entered. A click in the Hierarchy takes the row itself |
| A value back to the prefab | `Back` in `editor/rows.rs`, `Targets::set_as_in_prefab` | Only of the row's own value: exactly what the prefab has, and nothing that an edit would take along, so the override is gone |
| The whole instance | `editor/instance_strip_crusty.rs` | Its prefab, every change with a way back, also one that the prefab has no place for any more, Apply All and Revert All, and Unlink in a menu, which asks first if changes without a place would be lost. An instance inside the prefab shows it read-only. Another prefab is a `RelinkCommand`: the changes stay in the link, and those that find their part and field count |
| A prefab in its own tab | `read_prefab_with`, `save_prefab`, `SceneDocument::prefab_root` | A `SceneDocument` as any other, whose path is that of a prefab: with one root, which cannot go or be doubled, and everything new below it. A save refuses to replace a file that it cannot read. A save writes the prefab file and then updates the instances in the other tabs. It is not played, cooked, streamed or kept among the recent scenes. The light and the sky to see it by are `NotInScene`, and one of its own is used instead; with a sun of its own there is no sky around it. Save All saves prefabs before scenes |
| Create Prefab | `make_prefab`, `MakePrefabCommand` (`editor/make_prefab.rs`) | The file gets the object and all below it, the scene an instance in its place with the id that the object had. What names a part of it elsewhere in the scene follows to the new id, also in an override whose part is away. The file is written before the command and stays after an undo; it goes only if the command fails |
| Apply | `plan_apply`, `Applied`, `ends` (`editor/prefab_apply.rs`), `app/prefab_apply.rs` in the client | A change becomes a `ChangeCommand` in the prefab's own document, which opens behind the scene, with ids as the prefab has them. In the scene it stays an override that waits, which only the open editor knows (`Waiting`). The save of the prefab updates all instances and then ends those without which the instance looks the same (`Base::needless`), through `CommandHistory::execute_keeping_redo` |

The path of the document is known to a resolve, so a command cannot place a prefab in itself.

**What counts as a change** of an instance (`Compared` in `instance.rs`). An object spawned from a prefab in a saved game (M19) can be written
the same way, as its link and these:

- Two values are the same when their `Value`s are, so a number that is typed again is no change. The first that differs on the way
  down decides the path: one override for each field. A vector or a list is one value.
  A map is compared by its keys, and each entry has an override of its own.
- A field inside a case of a choice has the case in its path (`Step::Case`). The override counts only while the prefab has that case.
  Another case is one override of the whole choice. An entry of a map that can be of several kinds is always one value.
- What was set as a whole stays that: with an override on a component, a later change of one of its fields goes into that override.
- An override that is there stays, also when the prefab gets the same value later. It ends in two ways: somebody sets the
  prefab's value by hand (`settle`), or it was applied to the prefab and that is saved (`needless`).
- One whose part or field the prefab does not have now changes nothing and stays in the file. It counts again when the target is back.
- The name, the position and the rotation of the root belong to the instance and are never an override. Its scale is one.
- A part that is gone is one override. What was below it in the prefab goes along and has none. An object that the scene added below a
  part is an entity of the scene.

### Reading and Editing a Scene (M18.1)

`scene/read.rs` turns a file into a `ReadScene` without touching a world: version first, then an
id for every entity, then parents. The editor, the standalone game and the tools read with it, and
`spawn_scene` makes the entities.

```
Hierarchy, Inspector, viewport, Add, shortcuts ──> App ──> CommandHistory ──> SceneDocument ──> world + root order
                                                                │
                                                       ids and saved data, no hecs::Entity
```

In the editor a scene is a `SceneDocument` (`editor/document.rs`): the world, the order of its
roots, and what is for the editor only (`EditorData`: folders, what is hidden, what is locked). Add, move, duplicate, paste, delete and `ChangeCommand` are `Command`s on it. Commands
hold ids, so a history stays good across Play and Stop and in a scene behind another tab. Every
state has a number, and a scene is unsaved when the current one is not the number that was saved.

**A change of values** is one command, `ChangeCommand`: any number of places (an entity's id, its name or one of its
components, a path in it), each with another value or none. So it is a field, a component that comes or goes, a name, a drag of
the gizmo, and an edit that takes other fields along. It is made in full or not at all, and then holds the way back
(`Value::changes_to`): only what is different, down to an entry of a map or a field in a case, so an undo leaves all else as it is by
then. What is gone by then is left out, and the scene counts as unsaved. One that changes nothing is no entry.
`CommandHistory::edit` makes one as a step of an edit that goes on, such as a drag or a text; `finish` ends that, and the whole is one
entry. The app ends it when the mouse and the keyboard let go, and before Play, a save, another selection, another tab and closing.
What is no edit yet then, a number that is half typed or a slider that is held, is forgotten (`InspectorPanel::forget_input`). A
save, an exit and the close of a tab first ask the field that somebody types in, in any window, to let go (`Context::leave_text`). It
does that after the keys that are still in the queue, and `App::after_typing` goes on once each window was drawn.

**Panels cannot write a scene.** Those of the engine and of plugins get a `SceneView` (`ecs/scene_view.rs`), which only gives shared
references, and leave what the user does in their `Edits` (`editor/edits.rs`). `App::take_panel_edits` puts that on the history after
the frame. While the game runs it takes only the values of the Inspector, for `PlayEdits`, and drops the rest. `Targets` makes the `ChangeCommand`s: set a place, add or remove a component, for one
object or for several at once, all of them or none. What no file has, such as whether a collider is drawn and where an animation is, is a
`PictureChange` (`editor/picture.rs`), without an undo. The test `engine/tests/scene_writes.rs` looks for writes in the rest of the editor.

**The Inspector** (`editor/inspector_crusty.rs`) draws the components from their descriptions. Those of the file that this build does
not know or cannot read are there, too, and can be removed. What the engine's own components have beyond their rows is in
`editor/component_looks.rs`: notes, rows without effect, fields that an edit takes along, what cannot be together, presets. The
description says the rest, for a component of a game or a plugin too, such as `label` and `at_most`.

**Several objects** show the components that all of them have. A row gets the value of the first one and those of the others
(`Rows::others`), says "Mixed" where they differ, for each axis of a vector by itself, and gives back a value for each object. So a new X leaves each
its own Y, and what is no different in one of them stays as it is there. `Targets::set_each` makes that one command: one entry, for all of them or for none.
The selection has an order (`editor/selection.rs`); the first one is the primary one, which has the gizmo.

**While the game runs** nothing in the panel can be changed. A strip under the tab says so, and `editor/read_rows.rs` draws the same
rows as text. Above them is what the game does with each component: its `transient` fields, which are in no `Value` and come from
`Schema::live` (`ComponentType::live`). What the game made has no id, and is shown like the rest.

**Add Component** is the same list to pick from, by category. What the object cannot get now comes last, with the reason.

**A body stands where its entity stands in the world** (`WorldPlace`): the position and the rotation of all its parents count, and
the scale does not make it bigger. The collision cook and the lines of the colliders use the same function. The place of a dynamic
body belongs to physics alone: its `Transform` is worked out from it, against its parent of that moment, parents first.
`PhysicsHoldSystem` does so again before the transforms go down the tree, so a parent that moves does not take it along.

**Bodies follow the scene.** While it is edited, `PhysicsFollowSystem` compares what each body was made from with the components and
makes anew those that differ (`PhysicsWorld::follow`). So no edit and no undo has to know of physics.

**Rows** (`editor/rows.rs`) draw any value from its description, one row for each field. They change nothing:
each `Request::Edit` has the path, the value before and the one after, and whoever has the value does it, with
`Value::put`. So they know no scene; what a value can name comes from outside, through `Objects` and the asset
browser. With `only_set` a value has only the fields that somebody set, as the values that an object gives the
variables of its graph (`object_values_crusty.rs`). What all of them share (sizes, label, the button at the end) is in
`editor/row_layout.rs`, which the list, the asset field and the rows build on, in this order. The label column goes with the width of the
panel; numbers side by side that would be too narrow for their digits go below their label.

**The list to pick from** (`editor/pick_list.rs`) is one, for assets and for objects, and so is the field that opens
it: a search that takes the keyboard once, a first row for nothing, and what the caller draws below. A new field
with a list uses both. Only the nodes of a graph have fields of their own, `GraphPickField` in `graph_pickers.rs`: they are scaled with
the canvas, and pick bones and parts of a limb, too.

## Node Graph Framework (Task 40)

`engine/src/engine/node_graph/` is the domain-agnostic graph layer used by
future animation/scripting/material/VFX/audio/AI tasks. No domain logic or
evaluators live here — consumers bring their own node libraries and backends.

- **Documents** (`doc.rs`): `GraphDoc` — plain data. Node *types* and *pins*
  are stable string slugs, node *instances* are doc-local integer ids,
  cross-asset references (subgraphs) are content-relative path strings.
  Node positions live in the asset, not GUI memory. Serialized as RON
  (`<name>.graph` / `<name>.subgraph`), byte-stable saves.
- **IO** (`io.rs`): version-envelope parse — the container version is probed
  before strict deserialization so container migrations can rewrite old
  documents.
- **Registry** (`registry.rs`): `NodeRegistry` — runtime `register()` is the
  primary API (Task 39.8 plugins call it from `Plugin::build`; the derive
  macros are just another caller). Descriptor-level invariants (pure vs exec
  pins, unique slugs) are enforced at registration.
- **Validation**: `validate_doc` (doc-local: edge types, exec rules, realm,
  fan-in) + `validate_refs` (cross-asset via `GraphResolver`: subgraph
  interface match, reference cycles). Unknown node types are errors but
  never data loss — docs load, render as "missing node", and re-save intact.
- **Migration** (`migrate.rs`): per-node-type version chains;
  `MigrationCtx::rename_pin` rewrites stored constants *and* incident edges.
  Golden fixtures under `node_graph/fixtures/` (`UPDATE_GRAPH_FIXTURES=1` to
  regenerate).
- **Macros** (`crates/node_graph_macros`): `#[derive(ScriptNode)]` /
  `#[derive(AnimationNode)]` generate `NodeDescriptor`s; optional
  `inventory`-based auto-registration backend (`register_inventory_nodes`).
- **Editor**: `editor/graph_editor.rs` (state, doc-local `GraphEditStack`
  undo with saved-cursor dirty) + `graph_editor_crusty.rs` (canvas UI on
  crusty-gui's `Canvas` pan/zoom primitive). Graph tabs mirror the
  MeshEditor pattern (`EditorTab::GraphEditor(key)`).

## Graph Execution (Task 45-A)

Graphs *run*. Plan and rulings:
[COMPLETED.md ▸ Task 45-A](roadmap/COMPLETED.md).

### Crate layout, and why

Three workspace crates outside the engine, because the interpreter has to be
able to leave:

| Crate | Owns | Depends on |
|---|---|---|
| `crates/node_graph_types` | documents, registry, descriptors, validation, migration, resolvers | serde, ron, `curve_asset`, `content_format` |
| `crates/node_graph_exec` | compiler (`Plan`), interpreter, node impls, `Effect` | `node_graph_types` |
| `crates/curve_asset` | `.curve` data + evaluation | serde, ron, `content_format` |
| `crates/content_format` | reads RON or its binary form, writes the binary form | serde, ron, rmp-serde |

None of them can see Vulkan, `hecs`, or the editor. That is the M6 insurance
policy applied to scripting (D8): client-first execution today, the *same*
interpreter compiled into a SpacetimeDB module later. CI enforces it — the
three crates are checked standalone and for `wasm32-unknown-unknown`
alongside `game_shared`.

The engine's `engine/src/engine/node_graph/` is a re-export shim plus the two
pieces that genuinely belong to the engine build (derive-macro markers,
`inventory` auto-registration).

### Compile pipeline

`GraphDoc` → **validate** → **flatten** → `Plan` (`node_graph_exec::plan`):

1. `validate_doc_with` + `validate_refs` over the whole reference closure.
   Errors refuse compilation; warnings do not.
2. Subgraphs inline through their interface, reroutes splice away,
   unreachable nodes are pruned — none of the three exist at run time.
3. Data inputs resolve to an `InputSource` (constant, another node's output,
   a variable slot) so the interpreter never searches edges.
4. A Timeline's outputs are its `.curve`'s track names, so compilation needs
   the asset: `CurveCache` prefetches every `curve_refs()` before compiling,
   and the same copy is what the interpreter samples. One source, so the
   descriptor the editor draws, the plan the compiler builds and the values
   the runtime samples cannot drift.

`GraphPlanCache` caches by content-relative path; **failures are cached too**
(a broken graph must not recompile sixty times a second to fail identically).
Invalidation bumps a generation counter, so live instances restart.

### Execution

`GraphInstance` is plain serializable data: variables, an activation list,
per-node state, a seeded PRNG. A tick drains queued events in phase order and
runs each activation until it blocks or finishes.

- **Exec vs data**: an impure node fires, *pulls* its data inputs backward
  through pure chains, performs its effect, then names the exec output to
  continue on. Pure nodes are re-evaluated per firing (no cross-statement
  caching in v1).
- **Latents** (`Delay`) suspend an activation and resume it on a later tick,
  loop stack and all — one data structure, so a `Delay` inside a `ForLoop`
  serializes correctly by construction. A `Timeline` is not a latent: it is a
  per-node ticker driven once per tick in a fresh activation, independent of
  exec flow (Blueprint-style), so a waiting `Delay` never stalls it.
- **Budget**: every activation runs under a step budget; exceeding it halts
  the instance with an error naming the node, which is how an infinite
  `WhileLoop` is a reported bug rather than a hang.

### Effect seam

The interpreter never touches the world. It emits `Effect`s
(`SetPosition`, `SpawnPrefab`, `Log`, …) into a buffer; `GraphScriptRunnerSystem`
(`engine/src/engine/scripting/runner.rs`) applies them, non-structural first,
then spawns/despawns. `SpawnPrefab` hands back an **alias** immediately and the
runner binds it to a real entity before the owner's next tick, so a graph can
spawn something and act on the handle.

Registered as the `graph_scripting` plugin (Task 39.8) behind a default-on
`graph-scripting` Cargo feature — the first plugin to exercise the full export
policy, since disabling it genuinely strips the interpreter from a build.

### Trace / viz

Tracing is a generic parameter (`TraceSink`), so `NoTrace` costs nothing and a
standalone build contains zero trace symbols. Editor builds keep a bounded
`GraphTrace` ring per instance; `graph_exec_viz.rs` maps plan-space hits back
to document space (an inlined subgraph lights its host node) for wire pulses,
node rings and value hover.

### Determinism discipline

All nondeterminism is injected: time comes from the runner, RNG is a seeded
per-instance PRNG, iteration order over instances and events is stable. A
determinism test runs the same graph + seed + inputs twice and compares the
effect streams; it has been in CI since P2, so a node that breaks it fails
loudly rather than quietly.

## Plugin System (Task 39.8)

`engine/src/engine/plugins/` is the engine/game/extension boundary. Author
guide: [PLUGINS.md](PLUGINS.md). Plan and rulings:
`roadmap/COMPLETED.md` ▸ Task 39.8.

### Two-tier model

**Tier 1 (shipped).** A plugin is Rust code compiled into the binary. Whether
it *runs* is decided at startup by `project.ron`. Toggling in the Plugin
Manager edits the manifest and prompts a restart — **restart-only, never a
rebuild**, because a shipped editor must be usable by people without a
toolchain. Dormant code in the editor binary is the accepted cost; shipped
*game* binaries strip via Cargo features at export.

**Tier 2 (out of scope, shape preserved).** Binary plugins over a C-ABI or
WASM seam at narrow extension points. Nothing here precludes it: registration
goes through runtime registry calls (never compile-time inventory as the only
path), plugin identity is a string id (never a `TypeId`), and the
`PluginContext` surface stays object-safe.

Rust has no stable ABI and the registry APIs are generic-adjacent, so a DLL
model for tier 1 is not available — this is the ecosystem consensus (Bevy's
model), not a shortcut.

### Trait and staged commit

```rust
pub trait EnginePlugin: Send + Sync {
    fn manifest(&self) -> PluginManifest;
    fn components(&self, registry: &mut ComponentRegistry) {}
    fn build(&self, ctx: &mut PluginContext) -> Result<(), PluginError>;
}
```

`components()` names the plugin's component types (▸ Serialization ▸ Component Schema). It
is asked of every plugin that is compiled in, on or off, so a scene keeps the data of a plugin that
is disabled. `build()` never touches live engine state. `PluginContext` is a **staging**
context: a scratch `Schedule`, a list of functions that make its resources, a `StagedRegistry` of
node types/domain pins/migrations, and vectors of lifecycle callbacks, panels
and settings pages. `PluginSet` commits a plugin's stage only when `build()`
returns `Ok` — a plugin that fails half-way registers *nothing*.

Commit order is preflight-everything-then-mutate:

1. resource `TypeId` collisions (with core or an earlier plugin) → error;
2. panel / settings-page id collisions → error;
3. `NodeRegistry::merge_staged` — itself preflight-then-apply;
4. `Schedule::append_from` (preserves stage, run criteria, enabled flag and
   access descriptor; reassigns insertion order), the resources, then
   callbacks/panels.

A plugin hands in how to **make** each of its resources (`ctx.add_resource`), and
the set keeps that: `PluginSet::insert_resources` gives the same to every world
that comes later, a tab or a new scene. `game_client/src/world_setup.rs` puts a
world together: what the game's schedule reads, what only the editor adds, the
plugins' resources, and the one `NodeRegistry` that all worlds share.

Collision policy differs by what is at stake: a **node id** collision skips
that descriptor and records a warning (a user's graph document references it,
so the plugin ends "enabled with warnings" rather than failing), while
**migration keys**, **resources** and **panel ids** are hard errors.

### Manifest and activation

`PluginManifest` carries `id` (permanent slug), `name`, `version`,
`description`, `author`, `depends_on`, `origin` (`Engine`/`Project`), `kind`
(`Runtime`/`EditorOnly`), `internal`, `module_path` and `cargo_feature`.

`ProjectConfig.plugins: Vec<PluginEntry { id, enabled }>` is the manifest.
Absent id = enabled (batteries included). Entries naming nothing in this build
are **preserved, not errors** — a project moved between machines must not lose
its intent. Renames need an alias (`PluginSet::with_alias`); without one the
old id orphans and the new id defaults to enabled, silently reversing a user's
disable. Build order is a topological sort over `depends_on`; a dependency
hole (absent, disabled, or itself failed) fails the dependent with
`MissingDependency`.

### Lifecycle callbacks

Registration alone is not enough — some plugin work happens at *content*
moments. `ctx.on_world_loaded(cb)` runs after **every** world population, and
all four moments funnel through one helper
(`game_client/src/world_population.rs`): editor startup, editor scene open,
standalone `load_world`, play-mode stop. Play-mode *enter* is
deliberately not one — nothing is loaded there; it resyncs Rapier with
edit-mode transform edits.

A callback failure is recorded in `PluginSet::failures()` as well as returned,
so the Plugin Manager stops calling that plugin Enabled; the record stays
(its committed systems really are registered). Each content moment re-runs
every callback, so the previous moment's world-loaded failures are *replaced*
— a hook that succeeds again clears its own row. Editor policy is
surface-and-continue (console + manager), shipped-game policy is fatal.

`ctx.register_debug_draw(cb)` contributes to the debug overlay: the engine owns
*when* it runs, the plugin owns *what* it draws.

### Restart flow

The manager's **Relaunch now** saves `project.ron` + layout, spawns a
replacement process (which parks on the parent's process *handle*) and exits.
Because it is a process exit, it refuses outright — with a console error, the
banner left pending — while play mode is active (the edit-world snapshot would
be lost), while any scene is dirty (scenes are never auto-saved for you), or
while a build is running.

### Editor extension points

`ctx.register_panel(id, title, factory)` adds a dock panel
(`EditorTab::Plugin(id)` ↔ `"plugin:<id>"`), and
`ctx.register_settings_page(...)` adds a Project Settings page — the seam the
Plugin Manager itself is built on. Panels receive a per-frame `PluginPanelCtx`
(a view of the scene, a place for edits, resources, play mode) rather than `&mut App`: both dispatch sites run
inside closures where `App` is already split into disjoint field borrows.

A `plugin:<id>` tab **always parses**, even when nothing registers that id, so
a restored layout degrades to a visible missing-panel placeholder instead of
silently reshaping itself.

### Export rule

Exports resolve activation at *build time* — a shipped game has no runtime
manifest and needs none. (The game run from its folder obeys `project.ron`, as the
editor does.) Builds pass
`--no-default-features --features <base + enabled runtime plugin features>`;
`--no-default-features` is mandatory because `default` contains the non-plugin
`hud` and `net`, which the base list carries back in
(`plugins::EXPORT_BASE_FEATURES`). A new default feature that no plugin owns
belongs in that list, or exports silently lose it.

The feature list is recomputed each frame from the *edited* project config, so
a build is refused while `project.ron` is dirty ("Save project settings
(Ctrl+S) before exporting") — an export must never consume a toggle the user
never committed. Module publishes (`MpServer`) read no features and are not
blocked.

**`EditorOnly` plugins never contribute a feature, regardless of enabled
state** — Unreal's Editor-module-type behaviour. Enabled-but-unused runtime
plugins *do* ship (registration references the code, so no LTO can drop it);
the mitigation is visibility — the build dialog lists what is going in — not
magic.

### What is deliberately not plugin-registrable

Components in scenes (needs a name-keyed registry with
serialize/deserialize/inspect — a reflection-lite arc), asset types/importers,
and render passes. See `roadmap/COMPLETED.md` ▸ Task 39.8; the component
registry is M18.2 in `roadmap/ROADMAP.md`.

## Animation at Scale (Task 41.5)

How hundreds of skinned characters run at frame rate, and where IK sits in
the frame. Plan and rulings:
[COMPLETED.md ▸ Task 41.5](roadmap/COMPLETED.md).
Runtime: `engine/src/engine/animation/` (components, `graph/runner.rs`,
`ik.rs`, `foot_placement.rs`); GPU side:
`rendering/3d/skinning.rs` + `deferred/deferred_renderer.rs`.

### Palette SSBO ring

All bone palettes for a frame live back-to-back in one large SSBO
(`SkinningBackend`), split into **5** regions; a draw addresses its palette
by a flat `palette_base` index. A region is read by two frames: the one that
wrote it, and the next, whose velocity target needs to know where things were.
So frame N gates on both frame N-5 and frame N-4. Five regions against the
renderer's 3-slot fence ring, deliberately: the render thread reclaims fences
*lazily* — frame N-3's fence is taken at the start of processing frame N's
packet — so with 4 regions the main thread would wait on a reclaim that requires
the very packet it is building. Both indices derive from the one packet counter
(region `% 5`, fence slot `% 3`); no second counter exists.

- **Handshake**: `PaletteRingSync` — the render thread calls
  `mark_done(slot, seq)` when it reclaims a fence; `begin_frame(seq)` on the
  main thread blocks until frames N-5 and N-4 are marked. A `PaletteSlotGuard` covers
  every packet consumed *without* a stored fence (no swapchain, recreate,
  acquire fail, render error), so the ring never stalls on an error path.
- **A fence slot owns its packet** (`InFlight` in `gpu_context.rs`). Whatever
  the packet holds by `Arc`, its meshes and its material table above all, lives
  until the GPU is done with the frame. A float window does the same with its
  previews.
- **State shared outside the packet**: everything else crosses in
  `FramePacket`. The exceptions are
  - `GeometryStore` and `TextureUploads`: their upload queues (the bullet below);
  - `SharedTextRenderer`: a mutex; layout shapes text on the main thread,
    the renderer flushes glyph uploads when it records;
  - `RenderHealth`: a count of presented frames and the first failure,
    written by the render thread and read by a `--smoke` run;
  - `PipelineRegistry` (editor only): an `ArcSwap` per pipeline; the main
    thread stores a rebuilt shader's pipeline, the render thread loads it
    once per frame.
- **The way back** is the `RenderEvent` channel, owned data too: the ids of new
  textures, errors, and in the editor the pixels of the viewport for the scene that
  `FramePacket::viewport_picture` names. For those the render thread waits until the GPU
  has finished the frame: once for a saved scene. A worker of the thumbnail cache writes
  them to `.thumbnails/` (`scene_pictures.rs`).
- **Uploads cross outside the packet** (`GeometryStore`, `TextureUploads`): the
  main thread adds a mesh, a page of props or a texture, the render thread copies it in a
  submission of its own before the next frame it submits. In the store and not in
  a packet, so a dropped packet loses no upload. Both are in `GpuContext`, beside
  the queue they depend on. The `GeometryStore` is the one part of `rendering/3d`
  that `rendering/common` knows.
- **Growth**: a frame that outgrows a region allocates a new buffer on the
  spot (`max(needed, 2×current)`), copies the already-written span; old
  buffers stay alive via the Arcs in in-flight command buffers, and the next
  frame reads its last regions there. Growth does
  **not** skip the ring wait (ruling R14): with two ring buffers behind one
  handshake, skipping is only sound if both were just replaced — and the
  wait is free in steady state anyway.
- **Upload gate** ("stable bases", ruling R6): the cursor always advances —
  every visible skeleton occupies its span in every frame's region (ruling
  R2: regions rotate, so presence is unconditional; `dirty` gates
  *evaluation*, never presence). Each region records `(entity, len,
  revision)` per write in frame order; a prefix-matching write with an
  unchanged `SkeletonInstance.revision` skips the memcpy. First divergence in
  a visit → the rest copies and re-records. O(1) per write, no hash map,
  self-heals on churn.

### Instances, culling and draws

Skinned and unskinned meshes share the gbuffer/shadow vertex shaders, so
both ride one instanced path. A second SSBO ring (parallel cursor in
`SkinningBackend`, same regions, same handshake) carries per-instance
`InstanceData { model, palette_base, material, mesh, rank, last, shadows }`
(96 B std430);
unskinned meshes use `palette_base = 0` (identity at
element 0 of every palette region).

- **The main thread does not cull or sort.** `render_loop::prepare_mesh_data`
  adds every (entity, submesh) to a `DrawList`, in the order of the entities.
  The packet carries one `DrawnMesh` for each mesh in it: its place in the
  shared blocks, its local bounds, its number of instances. An instance names
  its mesh and its rank among that mesh's instances.
- **Props stay in one buffer per world** (`3d/props.rs`). A worker stages a list, the main thread
  adds it to the `PropArena` once. The packet shares a snapshot of the pages to draw and carries
  the material index of each kind. The manifest gives each page its range and each kind its
  ranks before any list arrives. Kinds come first in the mesh table. Test and list each run
  a second time over groups of 64 on the pages present. Both dispatches feed the same draws.
- **The GPU culls** (`3d/gpu_cull.rs`, `shaders/cull/`) for a list of views, now
  the camera and the four cascades of the sun's shadow. Five compute passes: test each instance's box,
  choose its level and set a bit at (mesh, level, rank); count the bits, in two steps; write each seen
  instance to its place in `visible`; write one command for each level of each mesh that has
  any, and their number for each block. A place follows from mesh, level and rank
  alone, so the order is the same in every run.
- **Each instance has a level of its own in each view** (`CullView::levels`, `geometry_store::Detail`): the
  coarsest whose error, times the instance's scale, is at most a pixel for the camera, at the nearest depth of its
  box, or a texel for a cascade. As far as a cascade reaches, its level is never finer than the camera's. What is
  shorter than two pixels is not drawn, nor into a cascade what is shorter than four of its texels.
- **A mesh has up to three coarser levels** (`assets/mesh_levels.rs`), other indices over the same vertices.
  An import and the cook make them and write them into the `.mesh`; the engine's own shapes get theirs when they
  are uploaded. Where two materials of a model meet, all corners stay (`Model::levels`).
- **One call for each block and view:** `draw_indexed_indirect_count`. The
  vertex shaders look up the instance or prop in `visible[gl_InstanceIndex]`; the geometry pass
  and each cascade have a set of their own, with their view's part of `visible`.
- **Skinned meshes** keep the bounds of their bind pose for the camera, and are
  always drawn into every cascade. The camera draws them whole. Their levels for the cascades come from
  `shadow_mesh.rs`, and may be off by a third of a texel.
- **A cascade sees only what casts a shadow** (`InstanceData::shadows`), skinned or not.
- **The CPU's test is the reference.** In a frame that is captured, the render
  thread reads the GPU's commands back, compares them with
  `Frustum::aabb_margin` for each instance, and takes the counters of instances
  and triangles and the fingerprint from the CPU's answer.
- **No matrices in push constants:** they are in the frame's uniforms
  (`deferred/frame_uniforms.rs`), and a cascade's pass gets its number. There is one
  buffer per ring slot, which the renderer writes from `packet.camera`, `packet.light_data`
  and `packet.shadows`. Geometry, shadow, SSAO, lighting and the debug views all read them. Set 0 is `{palette region, frame
  uniforms, instance region, visible instances, prop arena}`. The geometry pass also binds
  the last frame's palette and instance regions and the prop material indices. Each slot
  keeps its sets until a buffer changes. The
  editor thumbnail/preview paths (`thumbnail.vert`) keep their own
  push-constant shader with fresh one-off buffers — single-mesh draws,
  nothing to batch, no ring discipline needed.

### Velocity and jitter

What anti-aliasing over several frames needs.

- **The velocity target** of the G-buffer says how far what a pixel shows has
  moved on screen since the last frame, in render pixels. The vertex shader
  computes each vertex twice, now and as it was: with the last camera, and the
  matrix and palette that the instance had. These are still in the ring, so
  nothing is sent again: `InstanceData::last` is the instance's place in the last
  region. `DrawList` finds it by entity, mesh and number of bones.
- **Where nothing is known of the last frame, velocity is zero.** For a new
  instance, `last` is `NO_LAST`. For the whole frame, `has_last` in the frame's
  uniforms (and the counter `has_last_frame`) is 0: the first one, after a resize,
  after a packet that was not drawn, and in another **shot**.
- **One type decides whether a frame goes on from the last one:** `LastFrame`
  (`deferred/last_frame.rs`), in the renderer, when the packet arrives
  (`DeferredRenderer::begin_frame`). It does if that was the frame before, the GPU got its
  commands (`frame_submitted`), it is of the same shot, and the ring still has the places
  of its instances, which only the ring knows. What the renderer keeps from one frame to
  the next asks it, and does not look by itself.
- **A shot** (`FramePacket::shot`) is the cut it began with and the camera
  entity that shows it. `GameWorld::camera_cut_id` changes with every `GameWorld::camera_cut()`,
  which `after_world_populated` calls, because entities of new contents can
  have the ids of old ones. Whatever makes the camera jump calls it too (Focus
  Selection, Play).
- **Jitter** (in render pixels) moves the
  picture. `Resolve` gives it, or `Drawing::jitter` where there is no anti-aliasing. It is not in the packet: the main thread does not know which frames were
  drawn. The renderer puts it in the projection of every pass that draws the scene, so what
  is rebuilt from depth fits. The last camera gets this frame's jitter as well:
  velocity then has none of it, and is exactly zero for a still scene.

### Anti-aliasing

`Resolve` (`deferred/resolve_pass.rs`, `resolve.frag`) runs after the particles and before
bloom, exposure and tone mapping. Each frame is drawn at another of 8 places in the pixel and
joins the mean of the last ones, which is then the picture that the passes after it read:
they know nothing of it.

- **It keeps two images from one frame to the next**, each twice, read and written in turn:
  the mean, and how far the scene was with the number of frames in the mean. They are there
  only while frames are resolved. A frame that does not go on from the last one (`LastFrame`)
  begins a new mean, and one that was recorded and not submitted takes the images with it.
- **The mean is read where the surface was:** by the velocity of the nearest of the 3 x 3
  pixels, so that an edge moves with what is in front. The sky has no velocity in the target;
  its place comes from the turn of the camera.
- **It is dropped** where all that was there was nearer than the surface can have been (what
  moved away uncovers it), and where the last frame had the edge of something that moves
  against what is behind it, and this one does not: a wire is too thin for the first.
- **Everywhere else it is held to the colours of the 3 x 3 pixels.** A wire thinner than a
  pixel is missed by some frames, and those pixels do not have its colour then: how much
  something stood out is remembered for a few frames, and may stay in the mean for so long.
- **Particles** have no velocity. They add how bright they are to the picture's alpha, and
  the mean counts less by the share that they have, in this frame or the last one.
- **What is drawn over the picture** (grid, debug lines, outline) has no jitter and is not
  resolved. What the scene hides of it is asked of a depth without the jitter, of the output
  size, which `still_depth_pass.rs` draws only for a resolved frame that has one of these. A
  debug view shows values, and the lines of the wireframe have no velocity, so a frame with
  one of these is not resolved either.
- **The scene may have fewer pixels than the picture** (upsampling, M16.15).
  `render_scale_percent`, 50 to 100, is each side of the scene in percent of the picture's.
  All up to the resolve has the *render size*: the G-buffer, ambient occlusion, the light and
  the particles. The resolve, and all after it, has the *output size*, and so do the choice of
  levels of detail and the streaming. `FrameUniforms` has both. `hdr_target` is the scene and
  `picture` what is resolved, one image while the sizes are the same.
  - A pixel takes the 3 x 3 texels around it, each by how near it is, and the frame counts for
    as much as the nearest one is near. So the frames fill in the picture's pixels in turn, and
    there are more places for the jitter, the smaller the scene is.
  - Textures are as fine as for the output size (`gbuffer.frag`).
  - Only the resolve can do it: a frame that is not resolved is drawn at 100%.
  - `DeferredRenderer::fit` makes the images anew when either size changes, at the start of a
    frame, and the mean begins anew.
- The setting is `PostProcessingSettings::anti_aliasing`, in the quality presets. Headless,
  `--no-anti-aliasing` turns it off; `verify` does so for each scenario without
  `anti_aliasing: true`.

### Debug views

`FramePacket::debug_view` says what the frame shows. For anything but
`DebugView::None` the graph has the pass `debug_view` (`deferred/debug_view_pass.rs`)
in place of `composite`: it draws one target of the G-buffer, the ambient occlusion,
which shadow cascade each point is in, or how many lights its cluster has, to the same
image. The lit picture has no reader then, and the graph leaves out the passes that make
it. With no view on, nothing is added to the frame.

### Sky and time of day

A scene with a `Sky` gets its light outdoors from the hour. Without one nothing changes.
What the ECS knows of it is in `ecs/sky.rs`, the light in `rendering/3d/atmosphere.rs`.

- **`render_loop::OutdoorLight`** makes the frame's `SceneLight` from the first
  `DirectionalLight` and the first `Sky`. It writes neither: a scene does not change by
  being looked at. The light keeps its colour, intensity and shadows; the sky decides
  where it comes from and what the air leaves of it.
- **`Atmosphere`** (`3d/atmosphere.rs`) is the air, after Hillaire 2020: tables of the
  sunlight that is left at each height, and of what light that was scattered more than once
  adds there. Making them takes about 10 ms, only when the sky's `air` or `haze` changes.
  `Atmosphere::color` is the colour towards a direction, `light` that of an hour: the sun,
  and the light from everywhere else for what faces up and what faces down, and its mean.
- **The sun goes around one axis,** `SunPath::axis`. The shadow maps have it as their up,
  so they do not flip when the sun passes overhead (`shadow::cascades_around`). It fades to
  nothing at the horizon, and then casts no shadow.
- **The picture gets it from `sky.glsl`:** `sky(towards)` is the colour in linear light,
  `sun_disc(towards)` the sun itself, to add to it. The compute pass `sky`
  (`deferred/sky_pass.rs`) works it out for 128×128 directions each frame, from the tables
  of the `Atmosphere`; the lighting pass reads that where nothing is drawn, and for
  the fog. The shader has the formula of
  `Atmosphere::color` once more, and a test on a device holds the two against each other.
- **The sky lights what is drawn** (`sky_light.glsl`, since M20.4). The second step of the pass
  `sky` adds up, for 24×32 directions, what a white surface that faces there sends back, and what
  surfaces of five values of roughness mirror from there. That and the sky itself are pictures which
  the GPU filters, one look for each: what is scattered, what is mirrored, the sky behind. Below the horizon comes `SkyLight::below`, the
  light of sunny ground, and on top of the sky `SkyLight::extra`, which is too little to see by day. `indirect_reflected`
  (`indirect_light.glsl`) makes of it what a surface sends to the eye, with the surface model of
  the sun; how much is mirrored is a formula, `mirrored_share`. Metal has nothing but what it mirrors. A
  scene without a `Sky` has its two colours instead, for both. Particles take the mean of all
  directions, `SkyLight::all`. Nothing hides the sky yet but ambient occlusion: indoors, metal
  shows it too, until the probes of M20.6.
- **Fog** (`left_by_fog` in `sky.glsl`) has the sky's colour in the direction of the pixel, so what
  it hides has no outline. Up to `Sky::fog_base` it is even, over that it thins by the
  height; the sum along the ray is a formula, which a test holds against small steps. The
  lighting pass puts it on what it lights, and particles take it off their light. The grid has none.
- **`SkyClockSystem`** moves the hour on in Play, with the game's time. Whatever else sets
  `Sky::hour` is as good: a clock that all players share can come later.

### Point and spot lights

`render_loop::LocalLightGather` puts them in `FramePacket::local_lights`: no hidden
ones, no test against the view, in the order of their entities. The packet holds at most
1,024 (`MAX_LOCAL_LIGHTS`), the nearest to the camera; the Console says so when a scene
starts to have more. Lights with a number that is none or infinite are left out. Their
positions are in the world, because the editor's interface can still move the packet's
camera. Which lights are the nearest was decided before that, so when the editor's camera
jumps in a scene with more than 1,024, the choice is one frame old. The renderer writes
them, relative to that camera, to a storage buffer beside the frame uniforms, one for each
ring slot (`FrameSetRing`). They cast no shadows.

**Clusters** (`deferred/light_clusters.rs`, `local_lights.glsl`): the view is cut into
16×9 tiles and 24 slices along the depth. The pass `light_clusters` sets, for each of these,
a bit for each light whose sphere touches the box around it. `lighting.frag` goes through
the bits of its pixel's cluster, in the order of the lights, with the surface model of the
sun. The test may let a light through that reaches no pixel there, and its spheres are
larger than they are by what rounding can move a pixel, so it leaves none out: the picture
is, to the last bit, that of the loop over every light (`FramePacket::every_light`). A frame that has no lights, or shows another debug view than
theirs, has no such pass.

In captured frames the counters `lights` and `lights_in_view` say how many there are and how
many spheres are not wholly outside one plane of the view, which near its corners is a few
more than touch it. `max_lights_in_cluster` is the most in one cluster. A captured frame with
clusters fails if a pixel is in reach of a light that its cluster does not have
(`DrawnClusters::check`).

For the lighting pass the editor does not reload `local_lights.glsl` and
`frame_uniforms.glsl`: the compute shader, which it cannot reload, and Rust have to agree
with them.

### Material table

Set 1 of the geometry pass holds every material (`3d/material.rs`): one
sampler, a storage buffer of `MaterialParams` (factors and texture slots), and
an array of textures with as many slots as are in use. It is bound once per
pass.

- **`MaterialStore`** (main thread) knows the materials by path. `asset_resolve`
  loads what a `MeshRenderer` names, and loads it again when one of its files
  changes, or when one of its textures is cooked. Index 0 is the fallback, for a
  mesh without a material. One that cannot be read is magenta, and so is one
  whose albedo cannot (`MISSING_COLOR`).
- **`MaterialTable`** is never changed. `MaterialStore::update` makes a new one,
  set and buffer, when a material came, changed or left, and the packet carries
  the table its instances' indices belong to. Frames in flight keep theirs. An
  index is published with its table and good for no other.
- **What nothing names leaves.** Every frame asks the store for all materials that
  entities name (`MaterialStore::want`). One that nobody asked for in 600 frames
  goes, so a spell that is cast now and then does not read its files each time. If
  the textures do not all fit, it goes at once.
  The textures belong to the materials: `TextureManager` only knows those that one
  still has, and the memory is free when the last frame that draws it is done.
- **Reload goes by file.** A material remembers the files it was read from:
  the `.matinst`, its parent, the textures. When one changes, it is read again
  into its place. If that fails, it stays as it was, and the message is in the
  Console.
- **vulkano does not know the textures of the set.** It would list every one of
  them again for each draw: 14 ms for 64 draws and 1,000 textures. The table
  holds them instead, and the G-buffer render pass has the memory dependency
  that vulkano would have made.

### Two-phase FK, retained model space

`compute_palette` is two phases on `SkeletonInstance`: (1)
`compute_model_space` walks locals parent-before-child into a retained
`model_space: Vec<Mat4>` (allocated once, reused — zero steady-state
alloc); (2) `refresh_palette_from_model_space` does `palette[i] =
model_space[i] * inverse_bind[i]` and bumps `revision`. Retained model
space is the IK substrate and gives bone sockets
(`SkeletonInstance::socket(name)`) for free. The space is the mesh's
**own space** — pre-inverse-bind, the same space `debug_draw.rs`
now reads directly instead of inverting binds. Phase 2 alone is the
re-entry point after IK edits model space.

### Parallel pose evaluation

`AnimGraphSystem::run` parallelizes only step 3 — the per-entity tick —
via rayon over `query::<(&mut AnimGraphRuntime, &mut
SkeletonInstance)>().iter_batched(64).par_bridge()`. Everything
structural stays serial, in `prepare`: stale-runtime removal and arming (plan
compile, clip prefetch — the only `AnimClipCache` mutation — component
inserts). So do the significance pre-pass and IK target resolution in `run`. The parallel closure
touches only that entity's two components plus an immutable clip-cache
borrow; per-thread `PoseScratch` lives in a `thread_local`, reused across
frames. An `evaluating: AtomicBool` brackets the parallel region and
`arm()` debug-asserts it is clear — any new serial-side work must stay
outside that window, and nothing inside it may touch `Resources`. Anim
events stay per-entity (`rt.events`, refilled in place), so ordering is
deterministic regardless of rayon scheduling.

### Update-rate throttling

Machine tick, slot tick and event collection run **every frame** (cheap, no
sampling); only pose evaluation + palette recompute sit behind the gate, so
a short play-once can never start, fire and end invisibly. Significance
comes from a serial pre-pass reading `AnimViewInfo` (camera position +
frustum, previous frame's camera; absent ⇒ full rate — tests, tools
and previews are unaffected): distance buckets with intervals `[1, 2, 4,
8]` frames, hysteresis, and entity-id stagger so buckets don't beat.
While the sun casts shadows, an entity off screen that casts one gets the interval
for its distance too: its shadow may be in view, and only the render thread knows
which are. Others get the slowest one, and never freeze. Forced evaluation overrides the bucket: active
crossfade/transition, active play-once, an event fired this tick, first
visible frame, first frame after arming, and the external hook
(`throttle.force_eval_external`, set by serial systems — foot-lock edges
use it). Skipped frames hold the last pose; no interpolation in v1.

### IK pipeline

Frame order per entity, inside the eval gate: machine → blend trees →
play-once overlay → `compute_model_space()` → `apply_ik` →
`refresh_palette_from_model_space()` — one palette pass, one revision bump.
Since 41.7 the local-space part is the pipeline walk
(`PipelineState::evaluate`: machines, root clips, layers, overlays) and
chains apply in wire order — see ▸ Animation Pipeline.

- **Solvers** (`animation/ik.rs`, pure, no ECS): two-bone analytic with a
  pole vector — supplied by the target, or (since 41.6) built by the runner
  from the current knee when the target carries none; a degenerate pole
  falls back to the chain's current bend plane — and look-at with an angle
  clamp. Solvers replace rotation +
  translation only — animated scale is never touched. Weight blends in
  model space per edited bone (`blend_model`: slerp/lerp, scale kept).
- **Chains from the graph**: `PlanIkChain { name, bones, solver,
  weight_param, foot }` compiles from `anim_ik_chain` nodes — since 41.7
  these carry Pose pins and form the pipeline canvas's IK tail, applied in
  wire order (`ik_order`); before 41.7 they were pin-less nodes on the
  machine canvas applied in node-id order (▸ Animation Pipeline). Bone
  names resolve to indices at arm time, refusals disable the runtime with
  an anchored message.
  `weight_param` is a declared Float, so states fade IK through the normal
  parameter contract; weight 0 skips the solve and all writes.
- **Targets**: `IkTargets` (world space, keyed by chain name) is resolved to
  model space in a serial pre-pass (`entity_world⁻¹ * target` — `Point` goals
  through `transform_point3`, `Offset` deltas through `transform_vector3`;
  `entity_world` from `TransformCache::get_world` — previous frame, the accepted render-path
  latency). That pre-pass is the only place IK touches `Resources`.
- **`apply_ik` order**: record each two-bone chain's *animated* tip, apply
  the pelvis offset (bone matrix + descendant re-walk) **before** the leg
  chains solve — so both feet can still reach — then per chain: solve,
  blend by weight, write model-space matrices, re-walk descendants from the
  unchanged animated locals. IK writes model space, never locals (the next
  evaluation overwrites locals anyway).
- **Foot placement** (`FootPlacementSystem`, serial, before
  `AnimGraphSystem`): configured on the IK Chain node itself (`foot`,
  `ankle_offset`, `pelvis` props — ruling R11); the system inserts
  `IkTargets` itself. Rays down from the recorded *pre-IK* foot position
  (a locked foot must not pin its own ray) via
  `PhysicsWorld::raycast_filtered` (normal + exclusion of the rig's own body
  or, for a rig child, its parent's). Since 41.6 the target is a terrain
  *delta* on the animated foot (`IkGoal::Offset`), not a pinned world point,
  and the lock latches on `<chain>_down` and releases on `<chain>_up`, reach
  failure or leaving the planting state — see ▸ Offline character & orbit
  camera ▸ Foot IK. Lock edges set `force_eval_external`. Pelvis drop
  measures against the entity's
  ground plane (not the oscillating animated foot height — ruling R12),
  clamped and smoothed; cosmetic only, the entity/collider never move.
  Raycasts run only in bucket 0; leaving the bucket removes the targets,
  releases locks and forces one eval so the pose snaps back to animated.

The `--stress-anim N --bench-secs S` flags on the standalone client spawn a
character crowd and write baseline metrics to
`.scratch/anim-scale/baseline-N.txt`; the acceptance capture (2026-09-03:
300 characters ≈ 271 fps, animation system 0.36 ms) closed the P8
clip-layout gate as "skipped" — numbers in `roadmap/COMPLETED.md` ▸ Task 41.5.

## Offline character & orbit camera (Task 41.6)

A playable third-person character on an offline scene:
`content/scenes/locomotion_demo.scene`, graph
`content/graphs/locomotion_demo.animgraph` (since 41.7 a pipeline root:
`State Machine → Layer(Idle_1 on mixamorig:Spine, weight aim) → foot_l →
foot_r → Output Pose`), real Mixamo clips in `content/anims/`. Close-out and rulings:
[COMPLETED.md ▸ Task 41.6](roadmap/COMPLETED.md). Gameplay code:
`game_client/src/systems/{player_input,character_movement,orbit_camera}.rs`
and `game_client/src/anim_bridge.rs` (`net_anim_bridge.rs` for net characters); components in
`game_shared/src/components.rs` (`CharacterMovement`, `PlayerInput`,
`OrbitCamera` — the config is in files, `#[schema(transient)]` runtime state
never is).

### Systems and schedule

All four are registered by `ClientGamePlugin` (`game_client/src/plugin.rs`)
with `RunIfPlaying`; the hosts (`app.rs` / `standalone.rs`) register none
of them.

```
world_setup::start_frame (time, then input), and multiplayer's step, before the schedule
PreUpdate: PlayerInputSystem → CharacterMovementSystem
           → CharacterAnimBridgeSystem → FootPlacement → AnimGraph → PhysicsStep
Update:    OrbitCameraSystem  (after GraphScriptRunner, before TransformPropagation)
```

- **`PlayerInputSystem`** activates each `PlayerInput.mapping_context`
  once, then writes `desired_dir` (camera-relative: the `OrbitCamera` whose
  `target` is this entity's GUID, else the first `OrbitCamera`, else world
  +X), `run` (sprint held) and `jump_requested` (jump just pressed).
- **`CharacterMovementSystem`** — the controller below. Writes
  `PhysicsWorld`, the yaw into `Transform`/`TransformDirty`, and the runtime
  fields `grounded`, `horizontal_speed`, `velocity` (Z-up).
- **`CharacterAnimBridgeSystem`** — offline twin of the net `AnimBridge`.
  Per `(CharacterMovement, Children)` the rig is the first child carrying
  `AnimGraphRunner` and **no** `CharacterRig` (net rigs keep the marker);
  one `LocalDeriver` per rig, `step(cm.velocity, cm.grounded, alive = true)`
  → `apply` onto the rig's `AnimGraphRuntime` params (`speed`, `grounded`,
  `alive`, `died`). Skips until the runner has armed a runtime (one frame
  after first sight). The demo graph's Blend1d thresholds equal the
  controller's `walk_speed` / `run_speed` (1.6 / 4.5) — the blend axis *is*
  the controller speed.
- **`OrbitCameraSystem`** — per `(Transform, Camera, OrbitCamera)`: target
  = GUID match on `EntityGuid.0`, else the first `CharacterMovement` entity
  (a root, so its `Transform.position` is read directly). `yaw += look.x ·
  sensitivity`, `pitch −= look.y · sensitivity` (clamped to
  `pitch_min_deg..pitch_max_deg`), `distance −= scroll · 0.5` — scroll is
  `InputManager::scroll_delta()`, not an Enhanced Input action. Pivot =
  target + `(0,0,pivot_height)` + right(yaw) · shoulder; boom =
  `raycast_filtered(pivot, −fwd, distance, exclude target body)`, shortened
  by 0.2 m on a hit; rotation `rotZ(yaw) · rotY(−pitch)`. Camera-entity
  convention in both hosts: local +X is the view direction, +Y screen-right,
  +Z up. Standalone grabs the cursor at startup (Confined → Locked → None)
  and Escape toggles it; the editor keeps F1.

Schedule discipline: the validator checks *pairs* within a stage, so every
system carries a direct `.after`/`.before` edge against each system it
shares data with (movement names `FOOT_PLACEMENT`, `ANIM_GRAPH` and
`PHYSICS_STEP`; the bridge names `PLAYER_INPUT`, `CHARACTER_MOVEMENT`,
`FOOT_PLACEMENT`, `ANIM_GRAPH`). Edges to feature-gated systems are
`#[cfg]`-gated the same way (`GraphScriptRunnerSystem`). Cross-stage edges
are legal (ignored by the per-stage pass; only the dangling-name check is
global). `plugin.rs::gameplay_systems_validate_against_the_host_schedule`
builds the real plugin set against stubs with the hosts' stages and descriptors and
runs `validate()` — the stand-in for a launch.

### Velocity-set capsule controller

D1: a Rapier **dynamic** capsule (half-height 0.5, radius 0.4, all
rotations locked, damping 0, never sleeps, collider friction 0) driven by
`PhysicsWorld::set_linear_velocity` every frame — not the M6 shared
`motion::step` (that collides against cooked chunks; one Rapier world
serves movement, grounding, foot rays and the camera boom). Per entity:

1. **Probe from the authoritative pose.** `centre =
   PhysicsWorld::body_position(handle)` — never `Transform.position`, which
   is the interpolated presentation pose (below). Capsule dims come from the
   entity's `Collider::Capsule` (`capsule_dims`; 0.9 / 0.4 fallback).
   Ground = `raycast_filtered(centre, −Z, feet + step_height, exclude
   self)` — reaching `step_height` past the feet keeps walking off a tread
   grounded. `jump_hold` (0.15 s after take-off) suppresses the probe so a
   still-grounded ray cannot overwrite the jump.
2. **Horizontal**: `accelerate_toward(xy, desired_dir × (walk | run speed),
   accel, decel, grounded, dt)`. Airborne with no input the velocity is
   kept (no decel mid-arc); with input `accel` applies in the air.
3. **Vertical**, grounded and not jumping:
   - *Step lift*: a knee probe (`KNEE_ABOVE_FEET` = 0.05 m above the feet,
     0.5 m along the heading) hitting a steep face (`is_step_face`, `n.z <
     0.5`) while the same probe at `step_height` is clear starts a lift to
     the step top (a downward probe ahead) + 3 cm clearance;
     `step_lift_vz = min(3 m/s, remaining / fixed_dt)` sustains it until the
     ground under the centre *is* the step top, input stops or a jump
     starts.
   - *Slope projection*: `slope_vz(xy, normal)` rides the plane under the
     body — or the walkable slope the knee probe sees ahead, so the body
     rides onto a ramp instead of being pressed into its foot (no snap
     during that transition). Walls keep `vz`.
   - *Snap with dead band*: `snap_vz(hit.distance, rest, fixed_dt)` pulls a
     floating body down, rate-limited to 3 m/s, zero within 2 cm
     (`GROUND_SNAP_DEADBAND`: contact-solver slack, not floating) or when
     penetrating; `rest = feet_on_slope(feet, radius, normal)` because the
     straight-down ray is longer on a slope. Flat and in contact ⇒
     `vel.z.min(0)`: keep whatever downward motion gravity and contacts
     produced (a capsule rolling off a tread edge must fall), never an
     upward residual.
   - *Standing intent* (`grounded && !has_input`): no ground following at
     all, `vz` kept — the snap would press an edge-balanced capsule (radius
     0.4 > tread 0.3) onto the tilted edge contact and shove it forward
     every step.
   - *Jump* is authored as an apex **height**: `vz = jump_velocity(
     jump_height, g · gravity_scale) = sqrt(2|g|h)` with `g =
     PhysicsWorld::gravity().z` (1.6 m ⇒ 5.6 m/s at 9.81).
4. **Friction by intent**: `set_friction(handle, standing ?
   standing_friction : 0)` — frictionless while moving (no dragging on
   risers and edges), grippy the moment input stops (no sliding off tread
   edges or slopes). Intent, not speed: a residual slide keeps the speed
   up, keeps friction off and sustains itself down a whole staircase.
   Colliders registered with friction ≤ 0 use Rapier's
   `CoefficientCombineRule::Min` (`register_entity`) so the zero wins the
   pairing; everything else keeps the default Average.
5. **Orient to movement**: above 0.2 m/s the yaw turns toward the heading
   at `turn_rate_deg`, written to `Transform.rotation` **and**
   `PhysicsWorld::set_rotation` — the fixed step copies the body's rotation
   back into the transform.

Corrections that feed the integrator (`snap_vz`, `step_lift_vz`) use
`PhysicsWorld::fixed_dt()`, not render dt; `set_timestep` sets
`integration_parameters.dt` together with the accumulator interval.

### Physics presentation

After the fixed-step loop of each frame each dynamic body is drawn between its last two
steps (`PhysicsWorld::shown`): `lerp(prev, curr, alpha)`, for a child brought below its parent, from a per-body
`prev_poses` snapshot taken before each step (initialised on register, cleared by
`rebuild_bodies_from_world`); rotation is slerped only for bodies with an
unlocked axis — fully locked bodies copy Rapier's rotation (the controller
owns that yaw). The in-loop `sync_physics_to_ecs` stays (it feeds
`Velocity`); presentation overwrites its position. So a dynamic body's
`Transform` is ≤ 1 fixed step behind the simulation, and anything that
needs the simulated pose (probes, distance checks) reads `body_position`.

### Rig-as-child contract

The player **root** carries `Transform`, `RigidBody` (dynamic capsule),
`Collider`, `CharacterMovement`, `PlayerInput`. The rig is a **child**
(`Parent` by GUID) with `Transform` (local offset `(0,0,−0.9)` puts the
mesh feet on the capsule bottom; rotation 180° about Z because a Mixamo
rig faces −X after import), `MeshRenderer`, `AnimGraphRunner` — no
`RigidBody`, no `CharacterRig`. The bridge picks the first such child and
never touches its transform; the camera boom excludes the *target's* body,
so the capsule must sit on the root; `FootPlacementSystem` excludes the
rig's own `RigidBody` handle, else the `Parent`'s (`exclude_handle`), so
foot rays do not hit the capsule from inside. The Camera entity is a root
with `Transform` + `Camera` + `OrbitCamera`; its authored pose is
overwritten on the first playing frame.

### Foot IK after 41.6

The 41.5 pipeline keeps its shape (chains on the graph, `IkTargets`
resolved serially, `apply_ik` on retained model space); what a foot target
*means* changed:

- **Conform by terrain delta.** `IkTarget { goal: IkGoal, pole: Option<
  Vec3> }`, `IkGoal::{Point, Offset}`. `place_feet` (`foot_placement.rs`)
  writes `Offset(terrain_delta)` per foot with ground under it:
  `terrain_delta = Z · clamp(contact_z − entity_z, −0.5, +0.6) + (normal −
  Z) · ankle_offset` — zero on flat ground at the entity's plane, so the
  animated swing clearance survives instead of being pinned to the ray
  contact. `apply_ik` (`two_bone_goal`) lands the delta on the
  **pre-pelvis** animated tip recorded at its top (the post-pelvis tip
  would apply the drop twice). Gameplay `IkTargets::set` still writes
  `Point`; look-at chains accept only `Point`. Rays still start from the
  last evaluation's animated foot (one pose-phase of lag).
- **Knee pole from the current pose.** `pole: None` ⇒ the runner uses
  `knee + ik::bend_direction(hip, knee, foot)` from this frame's model
  space; within 1 cm of straight it keeps the previous direction
  (`ArmedIkChain::pole_dir`), model +Y last. Foot placement never writes a
  pole.
- **Foot lock** lives on `FootState` (`held: HeldContact`, `lock_state`,
  `release`, `release_requested`), not in the `IkTargets` entry — the entry
  stays "what the terrain says" so the reach fallback and the release blend
  have it beside the held point. Latch on `<chain>_down` (held = animated
  foot world position + delta, the clip's plant pose; no ground ⇒ no
  latch), recording the planting `machine.current_state()`. Release on
  `<chain>_up`; on reach failure (`apply_ik` finds `|hip → held| > 0.98 ·
  (l1 + l2)`, uses the offset target that frame and sets
  `release_requested`, consumed by `place_feet` next frame); or when the
  machine leaves the planting state (Idle never fires `_up`); since 41.7
  also when a whole-body Play Once starts (▸ Animation Pipeline ▸ Events
  and foot locks). Every release
  blends 0.1 s (`RELEASE_SECS`) from the held point to the offset target;
  every edge sets `force_eval_external`.
- **Footfall events are authored by tool** (`animation/footfall.rs`,
  `#[ignore]` test `author_footfall_events`, run with `--ignored
  --nocapture`): samples each clip's foot height at 120 Hz on the real
  skeleton (up axis detected from the bind pose), keeps circular minima in
  the lower 30 % of the range ≥ 0.15 s apart, enforces alternating feet
  (`alternate_feet`), and rewrites `foot_{l,r}_down` at the plant and `_up`
  at +40 % of the interval to the next plant. Every existing `foot_*`
  marker is replaced on each run.
- **Clips from separate files**: `cargo xtask import-anim <source> <folder>
  [--scale S]` (or the import dialog's "Animations only") adds a source for its
  clips alone; at arm time `ClipSet::armed_for` remaps channel bone indices
  by name onto the skeleton (`AnimClipCache::armed`, memoised per (path,
  bone-table hash); dropped bones printed once), filled into
  `AnimGraphRuntime.clips` in `run` step 2 because `arm()` runs before the
  entity has a `SkeletonInstance`.

## Animation Pipeline (Task 41.7)

The `.animgraph` root is a constrained pose graph in the Unreal AnimGraph
shape: *what the character does* is the state machine, *how the final pose
is assembled* is the pipeline — pose sources → per-bone layers / overlays →
IK tail → Output Pose. The state machine is one node on that canvas. Close-out and
decisions: [COMPLETED.md ▸ Task 41.7](roadmap/COMPLETED.md). Code:
`animation/graph/pipeline.rs` (node set, plan types, compiler walk,
upgrade), `plan.rs` (`Compiled`, `compile_machine`), `machine.rs` ▸
Pipeline evaluation (`PipelineState`), `runner.rs` (arming, `tick_entity`),
`foot_placement.rs`; editor: `graph_editor.rs` (`CanvasScope`,
`compile_report`), `graph_editor_crusty.rs` (chips, breadcrumb, warning
paint), `anim_graph_preview.rs`.

### One flat document, two node families

Regions cannot nest (`regions: BTreeMap<owner, GraphRegion>` is one level
deep: a state's blend tree, a transition's rule), so the pipeline is not a
container around the machine: both families live in the document's one
`nodes` list and are partitioned **by type**.

| Family | Types | Canvas |
|---|---|---|
| machine | `anim_entry`, `anim_state`, `anim_state_alias`, `anim_transition` | Machine scope (the pre-41.7 canvas) |
| pipeline | `anim_pipe_machine`, `anim_clip` (root source), `anim_pipe_layer`, `anim_play_once`, `anim_ik_chain`, `anim_pipe_output` | Pipeline scope (the root) |

Edges partition with their endpoints (`anim_flow` = machine, `anim_pose` =
pipeline); a wire straddling families is a compile refusal and cannot be
authored (pin domains differ). Regions keep their owner-id keying.
Comments and groups carry `family: Option<String>` (container v4; `None` =
machine, written only when set so script graphs do not churn).
`anim_node_registry()` stays the **union** — the editor opens, validates,
migrates and themes the flat document against it; `anim_machine_registry()`
/ `anim_pipeline_registry()` are the per-scope palette subsets (R1, R25).

### Pipeline node set

Every pipeline node speaks `anim_pose` pins: `pose` out; `in`, or `base` +
`layer` on a Layer.

- **State Machine** `anim_pipe_machine` — out Pose. `graph` empty = this
  document's inline machine (exactly one, required, U4; it is `rt.machine`);
  a path = a nested `.animgraph`'s machine, evaluated as its own
  `AnimMachine` in `extra_machines`.
- **Clip** `anim_clip` — out Pose. A root source with its own clock
  (`RootClipClock { prev, time }` — the span is needed for event crossings;
  it only grows, the sampler wraps: root clips always loop, U3), `speed`
  and event track.
- **Layered Blend Per Bone** `anim_pipe_layer` — in Base, Layer; out Pose.
  `bones` (mask roots, comma list; empty refuses — a Layer with no mask is
  a bug), `weight_param` (declared Float), `include_root` (default true).
  Base then Layer is the fixed evaluation order and the slot-arbitration
  order for sibling branches.
- **Play Once** `anim_play_once` — in/out Pose. Existing props + `bones`
  (empty = whole body). One overlay channel; **wire order** (the post-order
  walk from Output, Base before Layer) replaces node-id order for "first
  triggered wins"; a node applies the clip only if *it* owns the playing
  slot, otherwise it passes the pose through.
- **IK Chain** `anim_ik_chain` — in/out Pose; model-space stage, wire
  order; foot config unchanged (41.5 R11).
- **Output Pose** `anim_pipe_output` — in Pose, exactly one.

### Compile

`compile_doc` runs the upgrades on a private `Cow` copy — a v3 document is
synthesised into a pipeline root there, so compile(v3) ≡ compile(upgraded)
by construction (R2) — then `compile_parameters` → `compile_machine`
(states / transitions / entry, refuses as before) → `pipeline::assemble`.
The root walk (`PipeCx::compile`) runs only for the root document: edge
hygiene over every wire, the Output / inline-SM counts, an IK-prefix walk
back from Output, the local-space tree, reachability. Refusals (D3,
anchored on the named node as `<kind> '<name>': …`): exactly one Output
with its input wired; every reachable pose input wired; stage order
`[sources] → [Layer | Play Once]* → [IK Chain]* → Output` (`'X' must come
before the first IK Chain — IK works in model space`); no fan-out, fan-in
only through a Layer's two inputs; no cross-family wires; an inline State
Machine that is reachable, at most one; `weight_param` declared Float. A
reachable loop always fans out, so D3.4 fires before the loop message (R6).

**Warnings** ride a new channel: `compile_anim_graph_with` returns
`Compiled { plan, warnings: Vec<AnchoredWarning { node_id, message }> }` —
unreachable pipeline nodes (`… is not connected to Output Pose and is
ignored`) and lifted nested slots / chains. The runner prints them once at
arm; the editor renders them dimmed on the node.

**Nested documents** (`anim_pipe_machine.graph` or a state's `graph`): only
their machine is consumed — their pipeline is never compiled or validated
(a nested plan has `machines = []`, `inline_machine = 0`, identity orders,
`compiled = false`, R4). Their slots / IK chains are lifted into the host
with a warning: host wired first, lifted after (state-nested in state
order, then pipeline-nested) — host chains always precede nested ones, the
legacy global id sort is gone (U2). Lifted slots become synthetic
whole-body `PlanPose::Overlay` entries (`mask: None`, `node_id` = the
nesting state / State Machine node) just downstream of the host's last Play
Once in post-order, else wrapping the root (R5).

### Plan

```rust
PlanMachineRef { node_id, source: MachineSource::{Inline, Nested { graph, plan: Arc<AnimGraphPlan> }} }
PlanRootClip   { clip: PlanClip, speed, node_id }
PlanMask       { roots: Vec<String>, include_root }          // symbolic; resolved at arm
PlanPose::{ Machine(i), Clip(i),
            Layer   { base, layer, mask, weight_param, node_id },
            Overlay { input, slot, mask: Option<PlanMask>, node_id } }
PlanPipeline   { root, slot_order, ik_order, compiled }
// AnimGraphPlan += machines, inline_machine: usize, root_clips, pipeline
```

`machines` and `root_clips` are in walk order (post-order, Base before
Layer — the published extra-machine tick order); `slots` / `ik_chains` keep
their pre-41.7 Vecs and `plan.ik_chains` stays globally id-sorted (index
space only); `slot_order` / `ik_order` are the wire orders with lifted
entries appended. Root clips join `clip_refs()` so prefetch and by-name
remap cover them. Masks stay **symbolic** in the immutable plan and are
resolved per skeleton at arm (`arm_masks`, serial, beside `arm_ik_chains`)
into `rt.masks: BTreeMap<node_id, Vec<f32>>` — keyed by host node id only,
since nested pipelines are never compiled and lifted slots carry no mask.
A missing root refuses (`layer #<id>: bone 'Y' is not in the skeleton` /
`play-once slot 'Name' (#id): …`); an empty mask warns and arms. Mask = 1
on listed roots (unless `include_root: false`) and every descendant, 0
elsewhere; overlapping roots union — a listed root nested under another
listed root is in even with `include_root: false` (R18).
`compiled: bool` (review F1) gates the order fallback: an uncompiled plan
(hand-built tests, the blend-space preview, nested plans) with empty orders
runs index order (R13); a compiled plan whose slots / chains are all
unreachable has empty orders and runs nothing. `PlanPipeline::slot_index` /
`slot_count` / `ik_index` / `ik_count` are the only readers.

### Runtime

`AnimGraphRuntime.machine` **stays** the inline machine (foot lock
`lock_state`, the preview mirror, viz and the acceptance tests kept
compiling) and gains `extra_machines: Vec<AnimMachine>` (`plan.machines`
minus the inline one; `extra_machine_index` maps between them, R9),
`root_clocks: Vec<RootClipClock>` and `masks`. `PipelineState<'a> { plan,
machine, extra_machines, root_clocks, masks, slot, params }` (`machine.rs`
▸ Pipeline evaluation) is the **one evaluator** the runner and the editor
preview share: `evaluate(clip_for, pose, scratch, level)` and
`collect_events(clip_for, out)`.

`tick_entity`: inline machine → extra machines (`plan.machines` order) →
root clocks → slot — the published parameter / trigger consumption order;
forced-eval aggregates crossfade / transition activity across all machines;
then, inside the eval gate, `PipelineState::evaluate(…, 0)` →
`compute_model_space` → `apply_ik` over `ik_order` → palette. Throttling,
parallelism and the serial resolution steps are untouched.

**Scratch allocation contract**: `level` is the first *free* `PoseScratch`
index for the callee (`evaluate_pose` and `PlayOnceSlot::apply` gained the
parameter; both hard-coded 0 before). Layer: evaluate Base into the
caller's `out` at `level`; take `level`, copy `out` into it, evaluate the
Layer branch into that buffer at `level + 1`, blend into `out` per bone
with `LocalBoneTransform::blend` weighted by `mask[b] × clamp(w, 0, 1)`
(non-finite → 0; `w ≤ 0` returns before any blend), release `level`.
Overlay: evaluate its input into `out`, then `slot.apply_masked(out,
level, mask)` (`None` = the pre-41.7 arithmetic bit for bit; a masked bone
at 0 is never blended). Steady-state frames allocate nothing; the pool
grows once to the pipeline's depth.

Slot arbitration (`PlayOnceSlot::tick`) runs in `slot_order`, IK in
`ik_order`; the `compiled` rule above decides what an empty order means.
`whole_body_slot(plan, slot)` answers "does an Overlay carry this slot
unmasked" — a slot the tree never mentions (hand-built plan) counts as
whole-body and is never overlaid.

### Events and foot locks (U1)

`rt.events` is cleared **once** per entity per tick, then every source
appends through `PipelineState::collect_events`: the inline machine, each
extra machine, each root clip, and the slot's own events exactly once —
emitted at the Overlay node that owns the playing slot and scaled by the
weight that branch is heard at (a Layer branch by `weight_param`, so a
zero-weight Layer is silent; Base-side sources by 1; the slot by its
envelope). A **whole-body** Play Once (`mask: None`) suppresses base events
by `1 − weight` as before; a **masked** Play Once suppresses **nothing** —
markers carry no owning bone, and the important base events (foot
`_down`/`_up`) live on the legs while masked overlays live on the arms.
Authoring rule: *masks that cover the legs do not silence footsteps; use a
whole-body Play Once for full-body actions.* `collect_anim_events` survives
as the legacy single-machine wrapper (tests, tools).

Foot-lock interruption: a lock is released (normal 0.1 s blend, forced
eval) when (a) the planting state is left (41.6), (b) a **whole-body** Play
Once starts — `PlayOnceSlot::started()` is set by `tick` and read by
`place_feet` next frame together with `whole_body_slot` (R12; the same
one-frame latency the `_down` / `_up` fires have), (c) the reach guard
trips, (d) `<chain>_up` fires. A masked Play Once never touches locks.
Pinned in `acceptance.rs` ▸ Pipeline runtime: a locked foot survives a
masked cast and keeps releasing on `_up`; a whole-body overlay releases it
on start.

### Migration (v3 → v4)

`migrate_container` 3→4 is a stamp, and `parse_graph` stamps *before* any
domain upgrade runs, so the trigger is **structural**: `needs_pipeline_root`
= has machine nodes and none of the pipeline-*only* types
(`anim_pipe_machine`, `anim_clip`, `anim_pipe_layer`, `anim_pipe_output` —
loose slots / chains are legal v3 content, R3). `upgrade_pipeline_root`
runs beside `upgrade_any_state` at the three load sites: the compiler's
`Cow` copy, both runtime loaders (`AssetFiles::graph`,
`ArmLoader::graph`, in memory), and the editor's `open` (`dirty +
migrated`, toast "Upgraded to pipeline root", R15). It adds the inline SM
and Output, chains existing Play Once nodes (id order) then IK Chain nodes
(id order) then Output, wired `pose → in`, on a row: SM at x = 0, moved
nodes at (i+1)·`PIPELINE_ROW_STEP` (260), Output last, y = 0; machine
positions, regions, variables and ids untouched. Comments and groups
enclosing only moved nodes (node position inside the rect, at least one)
are tagged `pipeline` and translated with their first node; everything
else stays untagged (R7). A document with pipeline nodes but no Output is
an authored deletion → refusal D3.1, never a re-upgrade. The shipped
graphs are v4 on disk, written by the `#[ignore]` writer test
`write_shipped_animgraphs_as_pipeline_roots` (real upgrade + canonical
serializer, idempotent; the demo's Layer is added there, R33) — rerun it
after any future upgrade step rather than hand-editing RON.

### Editor: two scopes, one state

`CanvasScope::{Pipeline, Machine}` on `GraphEditorState` (animation
documents only; `from_doc` starts at Pipeline). `CanvasScope::of_type` =
`is_pipeline_node` ? Pipeline : Machine — the machine scope shows
*everything that is not a pipeline node*, so reserved / unknown types stay
where the old canvas showed them and no node is invisible on both canvases
(R20). One predicate family answers every question: `node_visible` /
`visible_nodes` / `visible_edges` / `comment_visible` / `group_visible` (by
family tag) / `annotation_family()`. `build_geoms` iterates
`visible_nodes()` — the single node filter; hit tests, marquee,
auto-layout, frame-all, find and the connect ghost read geoms and inherit
it; wires follow (`build_wires` drops endpoint-less wires); annotations
filter at their five direct sites. `is_animation()` gates that meant
"machine geometry" (compact cards, border wires, connect ghost,
state→state drop) became `is_machine_scope()`; document-level ones (layout
profile, preview band, panels, find) stay.

- **Switching** — `set_scope` (via `enter_/leave_machine_scope`): closes an
  open rule peek (settling its edits, R22), cancels gestures, clears
  selection and popovers, swaps `view` ⇄ `scope_view` (first visit →
  `frame_all_on_open`). The per-user sidecar persists `pipeline_view()`
  only; the machine view is session-only (R23). `reveal(id)` switches to a
  node's family; F8 / locate onto the other canvas switches and re-queues
  the locate for the next draw, since this frame's geometry is the old
  canvas's (R26).
- **Navigation**: double-click / PageDown on the inline SM enters
  (`is_inline_machine`); a nested SM opens its file through the existing
  open-request path; PageUp: close rule → leave machine → ascend the file
  chain. Breadcrumb `‹graph› › State Machine › rule: …` — the machine
  crumb is derived from `scope`, never pushed on `nav_back` (file paths
  only, R24). `open_rule_scope` switches to the machine scope itself, so
  F8 / find hits into a rule work from the root.
- **Palette** lists the scope's subset registry; placement, validation and
  commit stay on the union the document was opened against (R25).
  **Paste** (animation only): the unknown-type refuse-whole gate first,
  then nodes of the other family are dropped with a toast (`N node(s)
  belong(s) to the other canvas — dropped`, R27); pasted and new comments /
  groups take the showing canvas's family tag (R21).
- **Header chips** occupy the tag slot — one right-hand mono slot per
  header (R28): `SLOT #2` / `IK #1` from `applied_order` (the last
  *successful* compile's `slot_order` / `ik_order`, kept across a refusal
  so chips do not flicker; host slots are the plan's first N, chains match
  by id + compiler name so a lifted child never claims a host chip;
  unreachable nodes wear none, R30), `LAYER · 2 ROOTS`.
- **Details**: Play Once + Bones; Layer Bones / Weight (Choice over Float
  variables) / Include Root; State Machine a plain `Graph` path field
  (empty = inline; typing a path nests it) with a read-only `Machine:
  inline` row, the ENTRY preview-mesh row mirrored through
  `set_preview_mesh`, and an enter caption — all hidden on a nested SM
  (R29).
- **Diagnostics**: `GraphDomain::compile_report` → `DomainReport { errors,
  applied_order }`; warnings are `DomainError { warning: true }` through
  the same `ErrorIndex` (`warned` set; error outranks warning on a node;
  the count chip turns amber when everything it counts is a warning;
  painted at `WARN_DIM`, R31). `anchor_anim_refusal` gained
  `anchor_pipeline_refusal`: every `<kind> '<name>'` shape, arm-time
  `layer #<id>` / `play-once slot 'X' (#id)`, the loop / before-IK /
  cross-family shapes (the last anchors on the consumer, R32), and the
  previously missing **IK chain** arm; the "needs" / "at most one" Output
  and inline-SM shapes stay document-level.
- **Template** (`new_animgraph_doc`): ENTRY → Idle in the machine, inline
  SM → Output on the row — already v4-shaped, so opening neither upgrades
  nor dirties.

### Preview

`AnimGraphPreview` owns the full pipeline state (inline machine,
`extra_machines`, `root_clocks`, `slot`, `masks`); `advance` ticks it in
the runtime's order (inline → extra → root clocks → slot) and evaluates
through `PipelineState::evaluate(…, 0)`; it collects no events.
`Mirror::of_runtime(name, &rt)` is the one place the mirrored field list
lives — `extra_machines`, `root_clocks` **and** `slot`, so the pane shows
a playing overlay (R16). Masks are armed against the **panel's** skeleton
via `arm_masks`, never copied from the entity, and a refusal is the pane's
`status` with the runtime's exact message (`diagnose` returns
`Result<masks, status>`, re-run on rebuild and on mirror change, R17).
Clips arm on **any** bone overlap (`bones_overlap`, review F2), like the
runtime; only a zero-overlap set stays unarmed so "bones don't match" can
still be reported. The blend-space preview keeps `evaluate_pose` — its
plan literal has no pipeline nodes (R19).

## Performance Profiling

The engine integrates puffin and Tracy for profiling:

```rust
crate::profile_function!();  // Profile entire function
crate::profile_scope!("render_meshes");  // Profile specific scope
```

View profiles with:
- **puffin_viewer**: Built-in Rust profiler UI
- **Tracy**: External profiler with detailed timeline

## Threading Model

Currently single-threaded with planned parallelization:

```
Main Thread:
├── Input polling
├── ECS systems update
├── Physics step
├── Render command recording
├── GUI update
└── Frame presentation
```

Future: System parallelization using rayon or custom scheduler.

## Memory Management

- **GPU Memory**: Managed by Vulkano allocators
- **Asset Caching**: Reference-counted with manual unload
- **ECS Storage**: Dense component arrays (hecs internals)
- **Frame Resources**: Ring buffer for per-frame allocations

## Error Handling

The engine uses `Result<T, E>` throughout:

```rust
// Recoverable errors use Result
pub fn load(&self, path: &str, holds: Holds) -> Result<Arc<ImageView>, Box<dyn Error>>

// Critical errors (Vulkan init) may panic with context
let device = create_device(&instance)
    .expect("Failed to create Vulkan device");
```

## Play Mode Architecture

Shipped in Task 24 (`engine/src/engine/editor/play_mode.rs`); the plan document is local-only history.

### State Machine

```
Edit ──(Play)──> Playing ──(Pause)──> Paused
  ^                 │                    │
  └────(Stop)───────┴────(Stop)──────────┘
```

**Eject** (F8, `App::toggle_eject`) is a flag beside this state, not a fourth one. It can be
set while Playing or Paused, survives a pause and ends with Stop. While it is set:

- the camera and the mouse are the editor's, and F1 does nothing;
- the game runs without input (`input::with_input_hidden`), and going back calls
  `InputManager::release_all`: `KNOWLEDGE.md` ▸ Input while ejected;
- collision still streams around the game's camera; the ground is drawn for the editor's.

### Snapshot/Restore

- **Enter Play**: Serialize scene to in-memory RON string (reuses `save_scene` path)
- **Stop**: Clear world, deserialize from snapshot, rebuild physics
- **EntityGuid**: `uuid::Uuid` component on every entity for identity across restore
- **Selection**: Stored as GUID, remapped to new Entity handle after restore
- **Values changed while it runs**: `PlayEdits` (`editor/play_edits.rs`) has an undo of its own, and for each edit what the
  user gave: the numbers of a vector that they typed, and not the others, which the game may have moved. A redo gives that again.
  Stop makes `PlayChanges` of it, by id and path. `PlayChanges::keep` gives it all to the scene as it is by then, with what the
  Inspector takes along, as one `ChangeCommand`, and leaves out what has no place or names an object that is not there. The chip
  and the list are `play_changes_crusty.rs`

### Run Criteria Integration

```
RunIfPlaying    → physics, gameplay systems
RunIfEditing    → editor-only systems
RunIfNotPaused  → systems that stop on pause
Always          → profiling, rendering
```

## Headless Runs (M11.2)

`game --headless` runs a fixed number of frames with no window, no surface
and no swapchain, and can write chosen frames to disk. It is the same client
or editor, driven by a plain loop instead of the `winit` event loop: a
headless run exercises the frame code a player runs, not a copy of it.

```text
main ──► HeadlessOptions::from_args ──► run_headless
                                          │  run_seed::set, clock::use_frame_time,
                                          │  user_files::ignore
                                          ▼
        StandaloneApp::new(Start::Headless, …)  /  App::new(Start::Headless, …)
                                          │  Renderer::new_headless (no surface)
                                          │  RenderThread with RenderOutput::Offscreen
                                          ▼
   per frame:  clock::advance(dt) → begin_frame → update → render → end_frame
                                          │ FramePacket
                                          ▼
   render thread: record → submit → wait for the fence → read back if captured
                                          │ RenderEvent::FrameFinished
                                          ▼
   main thread: CaptureSink writes frame_NNNNN.png, then counters.json
```

| Piece | Where | What it does |
|---|---|---|
| Surfaceless bootstrap | `core/vulkan_context.rs`, `core/logical_device.rs`, `Renderer::new_headless` | Instance with no surface extension, device chosen by graphics queue alone, `khr_swapchain` not enabled. `Renderer::swapchain_state` is `None`. |
| Offscreen target | `rendering/render_thread.rs` (`RenderOutput::Offscreen`) | A `B8G8R8A8_SRGB` image the size of `--size`. The standalone build composites the scene into it; the editor draws its UI into it over the viewport texture. |
| Step lock | `RenderThread::wait_frame_finished`, `FrameAck` | The render thread answers every packet once the GPU has finished it. The main thread waits for the answer, so the two threads never overlap and events arrive on the same frame every run. |
| Fixed time | `utils::clock` | `run_headless` advances it by `--dt` once per frame. `GameLoop` returns that step as the frame delta, and `CrustyGui` and the editor's timers read the same clock. |
| Run seed | `utils::run_seed` | `--seed` replaces OS entropy for new entity and material ids and is folded into script-graph and particle seeds. |
| Synchronous loading | `WorldStreamer::synchronous`, `ThumbnailCache::synchronous` | Every cell, collision chunk and thumbnail a frame asks for is ready before that frame is drawn. The IO workers stay; only the waiting changes. |
| User files | `utils::user_files` | Window geometry, dock layout, preferences, key map and graph view state load as defaults and are never written. |
| Validation | `--validate`, `core::validation_error_count` | Turns on `VK_LAYER_KHRONOS_validation`. `main` exits non-zero when any error was reported. Works with a window too. |
| GPU memory | `rendering/common/gpu_memory.rs` (`GpuAllocator`) | Wraps vulkano's allocator and totals the logical size of every live buffer and image, including the UI library's. Reported as `RenderCounters::gpu_memory_bytes`. |

`DeferredRenderer` builds its two `PresentSrc` render passes only when the
device has `khr_swapchain`; a headless device has no such layout.

A headless editor opens no audio device, file watcher, gamepad or network
session, and stays in Edit mode. With a window or without, `--scene` replaces the
project's start-up scene.


## Visual Verification (M11.3)

`cargo xtask verify` runs every visual scenario as a headless run and
compares what it captured with committed goldens. It is how a change to
rendering or to the editor is checked on a machine with no GPU, and the
Linux CI job runs it on a PR labelled `run-ci`.

```text
tests/visual/<track>.ron ──► scenario::load_all ──► one build per feature set
                                                      │ cargo build … --bin game
                                                      ▼
   per scenario:  game --headless --scene … --capture <target>/visual/<name>/
                                                      │ frame_NNNNN.png, counters.json
                                                      ▼
   reference.json == device and driver of the run?  ── no ──► stop
                                                      │ yes
                                                      ▼
   counters == golden counters.json (exactly)
   each frame  == golden frame (golden_image::compare, exact unless the
                  scenario sets a tolerance)
                                                      │ a frame differs
                                                      ▼
   frame_NNNNN.expected.png and frame_NNNNN.diff.png beside the capture
```

| Piece | Where | What it does |
|---|---|---|
| Command runner | `tools/xtask` (`cargo xtask`, alias in `.cargo/config.toml`) | One Rust program for Linux and Windows; each command is a module. It depends on no engine crate, so it builds in seconds. |
| Local server | `xtask::spacetime`, `xtask::world` (the databases of one world); `cargo xtask host`, `cargo xtask publish-data`, `cargo xtask zones-check`, `cargo xtask idc-check` | Starts SpacetimeDB with data, signing keys and CLI config in a directory of its own, publishes, calls, queries, stops. The public key that the server hands out tells it from any other on the port. `host` leaves the server running for clients, with one database or with `--zones` one for each zone of the world manifest (`game_shared::zones`); `publish-data` gives a running world only its abilities. `zones-check` hosts four, runs `game_client_net/tests/zones.rs`, kills the server, hosts them again and runs `tests/seams.rs`; `idc-check` runs `server/idc_check` (two modules, one calling the other) on a free port, in a temporary directory, and stops it. |
| Server gate | `xtask::server_gate`, `tools/net_bots`; `cargo xtask server-gate` | Runs each load scenario on a new local server with 2,000 offline players. `net_bots` are headless clients on the game's own network and prediction code, 50 per process, five per thread; all count the same window of wall-clock time and print it as JSON. The command adds the tick times from the module's log and the CPU and memory of both sides, and holds each number against its bar (in `server_gate.rs`; the run that decided is in `COMPLETED.md` ▸ M13.4). `seam-<bots>` and `seams-<bots>`, which are not part of the gate, host the zones of the world manifest instead, one database each, and share the offline players out. Their bots play in the first two or four, and ticks and round trips are told for each zone, ages and links for the worst border. In `seams` they also cross, and the handoffs are timed and audited. |
| Handoff check | `xtask::handoff_check`, `xtask::handoffs`, `net_bots`' `crowd`; `cargo xtask handoff-check` | 50 players cross a border together while the server is killed, 20 times, and go back and forth while a zone gets another build. After each fault the logs (`handoff_log`) and the rows of all zones have to fit: every transfer ended as one of the two, every player is there once. `server-gate seams-<bots>` runs the same audit at its end |
| Scenarios | `tests/visual/*.ron`, one file per track; `xtask::scenario` | `name`, `scene`, `features`, `frames`, `capture`, `size` or `preset`; optional `replay`, `args`, `tolerance`, `limits` for counters, `golden_of`, another scenario to compare with, `similar_to`, one whose golden it must look like by a least structural similarity, as a whole and, if it says so, at the edges, `trail`, the place where a thing has been and nothing of it may be left, `writes`, the files that the run writes in a copy of the project, `project`, another project that the scene is of, and `server`, what the database of a local game server has to answer afterwards. Those with a server run only with `verify --server`, which `server-gate` begins with, because CI has no SpacetimeDB. |
| Goldens | `tests/visual/golden/<name>/` | The expected `frame_NNNNN.png` files and a `counters.json` with the per-frame counters only. |
| Reference platform | `tests/visual/golden/reference.json` | The device and driver strings the goldens were made with: Mesa's lavapipe on Linux. `verify` pins the loader to lavapipe (`VK_LOADER_DRIVERS_SELECT=*lvp*`), the CPU features lavapipe compiles for (`GALLIUM_OVERRIDE_CPU_CAPS=sse4.1`) and its vector width (`LP_NATIVE_VECTOR_WIDTH=256`), and stops when a run reports another driver. |
| Comparison | `crates/golden_image` | `compare(actual, golden, tolerance)` counts the pixels that differ and draws them in red over a dimmed golden. `similarity(a, b)` is the mean structural similarity of two images. `compare_in` and `similarity_in` look at the pixels of a `Mask` alone, for `trail` and the edges of `similar_to`. The `crusty-gui` snapshot tests use the same crate with their own tolerance. |
| Output | `<cargo target dir>/visual/<name>/` | The captures of the last run. CI uploads the folder as the `visual` artifact when `verify` fails. |

Off Linux, `verify` compares the counters and leaves the images in the
output folder: pixels from another driver are not comparable with the
goldens. `--bless` copies whatever differs over the goldens, and only runs
on Linux.

## Replay and UI Automation (M11.4)

A headless run can be driven by a script and can say what is on screen by
name. An agent uses the two together to check a change it cannot see: click
through the editor, capture frames, and assert on widgets.

```text
winit event ──► HostInput::from_window_event ─┐
                                              ├─► App::handle_input / StandaloneApp::handle_input
replay step ──► Replay::before_frame ─────────┘      │ UI queue, hotkeys, InputManager
       ▲                                             ▼
       │ widget_point(path)                    the frame runs
       │                                             │ every widget calls Ui::record
  UI tree of frame N-1  ◄──── Context::ui_tree ◄─────┘
       │
       └─► Replay::after_frame: AssertWidget, AssertCounter      Capture ─► frame_NNNNN_<name>.png
```

| Piece | Where | What it does |
|---|---|---|
| Host input | `engine/src/engine/input/host_input.rs` | `HostInput`: key, mouse button, cursor, wheel, modifiers, focus, raw motion, in winit's plain value types. A window event is converted to it; a replay builds it, which it could not do with a winit `KeyEvent`. |
| One input path | `App::handle_input`, `StandaloneApp::handle_input` | The UI queue (`CrustyGui::handle_input`), then the hotkeys that act at once, then `InputManager`. `handle_window_event` keeps only resize and file drops. |
| Widget paths | `crates/crusty-gui/src/ui_tree.rs` | `Ui::named` opens a scope (`Ui::named_in` several), `Ui::named_field` a labelled value row, `Ui::name_next` names one widget. A widget's default name is its label. |
| UI tree | `Context::record_ui_tree`, `Context::ui_tree` | Off by default. When on, every widget adds an entry during the frame (`Ui::record`): path, kind, visible rectangle, text, enabled, focused, checked, value. `Ui::interact` adds one for a region drawn by hand. |
| Click point | `Context::widget_point` | The centre of a widget's visible rectangle, or a `Lookup` saying why a click cannot reach it: missing (with the nearest paths), ambiguous, out of view, or covered by a popup, menu or window. |
| Replay | `game_client/src/replay.rs` | Parses the file, turns each step into events on the frames it takes, sends them before a frame and checks asserts after it. `Host` is what it needs from an app: input, a dropped file, the camera, the counters, the UI, and `take_script_error`, by which the app stops a run that did what a headless run cannot. |
| Drop targets | `crates/crusty-gui/src/dock/area.rs` | While a tab is carried, `record_drop_targets` lists where it can be dropped as `dock/drop/<leaf>/<zone>`, and the carried panel is drawn under `dock/ghost/<tab>`. |
| Flags | `game_client/src/headless.rs`, `run_headless` | `--replay <file>` and `--dump-ui <file>`, both only with `--headless`. A replay's `Capture` frames are added to the capture list before the run starts. A run its script stops exits with code 3 (`ScriptFailed`). |
| Scenarios | `tests/visual/infra.ron`, `tools/xtask` | `replay: "…"` runs a scenario under a replay. `verify` fails it when a step fails, and when the run changed `content/` or a settings file beside it; one with `writes` runs in a copy. |
| Panel names | `game_client/tests/replay.rs` | One test per group of surfaces walks to each and checks it with the `AssertNamed` step: the default layout, the Inspector's sections, the Assets tab, the graph and animation canvases, the other document editors, the settings windows, the dialogs and the popups. |

The dock scopes every panel as `dock/<tab id>`, so the paths of a panel's
widgets do not change when the panel is moved. Containers scope what they
hold: a collapsing header, a window, a menu, a combo box and a tree node
hold their contents under their own path, and a context menu's items are
under `context`.

What a panel draws by hand is named where it is drawn. A list names its
rows by what they show, not by position: an entity by its name, an asset
by its path, a graph node by its title, a plugin by its id. A row that is
scrolled out of its list and not drawn stays in the tree all the same
(`Ui::record_hidden`, with the id the row has when drawn), with an empty
rectangle, so a script is told to scroll, not that the row is missing. A
graph node off the canvas, or under another node, is recorded the same
way.

A replay delivers the input of frame N before frame N starts, as a window
does, and looks a widget up in the tree of frame N-1. A press and its
release fall on different frames.

## Windowed Smoke Test (M11.5)

A headless run has no window, surface or swapchain, so `verify` cannot see
that path break. `cargo xtask smoke` runs the game, the game with a streamed world and
the editor in a real window and reads the exit code.

```text
cargo xtask smoke ──► three runs, one build per feature set (as verify)
        │
        ▼  per run, in a process group of its own, at most 180 s
  [xvfb-run -a -s "-screen 0 1920x1080x24"]  game --smoke --validate [--scene …]
        │                                      │ output → <target>/smoke/<name>.log
        ▼                                      ▼
  exit 0, and no project file changed    Smoke (game_client/src/smoke.rs)
                                           frame 60: window.request_inner_size
                                           frame 120: leave the event loop
                                           after it: stop the render thread,
                                             then the verdict (Smoke::finish)
```

| Piece | Where | What it does |
|---|---|---|
| The flag | `game_client/src/smoke.rs`, `main.rs` | `--smoke` counts frames, asks the window for a size 160x90 smaller after frame 60, and after frame 120 leaves the event loop. It ignores the user files, connects to no server and does not take the mouse. Windowed only. |
| The verdict | `Smoke::finish`, then `Smoke::verdict` | Taken after the event loop has ended. Passes when the app started, all 120 frames ran, the render thread reported no failure, the window took the other size, a swapchain of that size was made after the request, and frames were presented to it. The `world` run (`--smoke-stream`) also has to show a streamed world and unload a cell of it: it moves the point the world is streamed around out and back (`Smoke::travel`). `finish` stops the render thread first, so the frames still queued when the loop ended count too; taking the verdict inside the loop would miss them. |
| Render thread health | `RenderHealth` in `rendering/render_thread.rs` | A count of presented frames and the first failure the thread met, readable from the main thread (`RenderThread::health`). The thread's failures go through `fault!`, which logs and records. |
| The command | `tools/xtask/src/smoke.rs` | Builds, runs the clients, stops one that hangs together with its display server, and fails a run that changed a file under `content/` or a `.ron` file in the root. Linux: virtual display, loader pinned to lavapipe. Windows: the desktop and whatever driver the machine has. |

A windowed game or editor that cannot start now exits 1, with or without
`--smoke`, and
`RenderThread::shutdown` drops the response channel before it joins the
thread: a render thread blocked on a full channel no longer keeps the
process from exiting.

**The swapchain follows the window, not the driver.** A driver may report a
swapchain as out of date after a resize; lavapipe on Windows never does.
When a packet's `window_dimensions` are not the swapchain's size, the render
thread asks the window (`core::swapchain::window_extent`) and remakes the
swapchain if the two really differ (`outgrown` in `render_thread.rs`).

**On both systems in CI.** The Linux and the Windows job each end with
`cargo xtask verify` and `cargo xtask smoke`, both on Mesa's lavapipe. The
jobs are in `.github/workflows/ci.yml`; `ci-label.yml` starts them for the
`run-ci` label, and `one-commit-labels.yml` takes that label and `gpu-check`
off when a PR gets a new commit.

| | Linux job | Windows job |
|---|---|---|
| Vulkan device | `mesa-vulkan-drivers` from Ubuntu | `scripts/ci_install_vulkan.ps1`: the LunarG SDK and lavapipe at fixed versions |
| `verify` compares | counters and images | counters; each capture must be drawn at its size |
| `smoke` window | a virtual display (`xvfb-run`) | the runner's desktop |
| Device tests | fail without a device (`CRUSTY_REQUIRE_GPU_TESTS`) | the same, and the install step fails without a device |

## Frame Timings and the Benchmark (M11.6)

`verify` says whether a frame is still right, and runs on a software
renderer. `cargo xtask bench` says whether it got slower, and its numbers
count only on the machine that measured the baseline.

```text
cargo xtask bench ──► one release build of the standalone client
        │
        ▼  15 rounds, every scene of benchmarks/scenes.ron in each
  game --headless --scene … --preset floor --timings <target>/bench/<scene>_<round>.json
        │                            │
        │        main thread:  begin_frame … packet sent      = cpu_ms
        │        render thread: packet received … submitted  = record_ms
        │        GPU: [start] [plankton + graph passes, a mark each] [UI, mark]
        ▼                            ▼
  frame N = mean of the fastest 2 of its 15 times,
            then p50 and p99 over the frames
        │
        ▼
  <target>/bench/report.json ──► benchmarks/baseline-5080.json: fails at +5% p50 or +10% p99, if also 0.005 ms slower
```

| Piece | Where | What it does |
|---|---|---|
| GPU timer | `rendering/gpu_timer.rs` | One query pool and a chain of timestamps: a pass's time is the distance to the mark before it. `RenderGraph::execute` marks every pass that ran, so a new pass is timed without being asked. |
| Who has one | The render thread, from `OffscreenConfig::timings` | Only a headless run with `--timings`. Every other run records the commands it always did. The queries are read after the frame's fence, and `FrameFinished` carries them as `FrameTimings`. |
| The first mark | `GpuTimer::start` | A command buffer of its own, before the frame's others, because vulkano moves barriers to the front of the buffer they are in. |
| The UI's mark | `CrustyRenderer::record` | Leaves the UI's command buffer open, so that the mark is its last command. |
| Quality presets | `presets/<name>.ron`, `rendering/quality.rs` | The frame size, `PostProcessingSettings` and `ShadowSettings`. `floor` is the defaults at 1080p, which a test holds it to. |
| Bench worlds | `--bench-world N`, `game_client/src/bench_world.rs` | N static boxes on a jittered grid, of 50 meshes and 20 materials (`content/scenes/bench/`), each drawn from the seed on its own. A test pins the hash of the world, so every platform and every renderer gets the same one. |
| Bench lights | `--bench-lights N`, `game_client/src/bench_world.rs` | Night, with N lights over the boxes: of four, three are point lights and one is a spot light. |
| Camera path | `--camera-path`, `game_client/src/camera_path.rs` | Timed positions and targets, Z-up. Applied after the scene's own camera; a streamed world follows it. |
| The command | `tools/xtask/src/bench.rs` | Builds, runs, combines, compares. `--check` fails when no baseline matches this machine; `--bless` makes this run the baseline. |
| The GPU job | `.github/workflows/gpu.yml` | `verify`, `smoke` and `bench --check` on the owner's RTX 5080, after a merge and for a commit labelled `gpu-check`. Exists only while the repository variable `GPU_RUNNER` is `true` (`docs/gpu-runner-setup.md`). |

`--timings`, `--preset`, `--camera-path`, `--bench-world`, `--bench-lights`, `--every-light`, `--supersample`,
`--hour` and `--day-minutes` work in the standalone build and with `--headless` only, `--offset` with `--headless` in both.

## Several Zones in the Client (M17.3)

A client plays in one zone and looks into those next to it, so that a border is not seen (ADR 0006, decision 5). Each zone is a
database, and each has a connection of its own.

```
                      SpacetimeNetClient (client.rs)
   login, enter_world, inputs, own rows │ abilities, cooldowns
                 ┌──────────────────────┴───────┐
           own: Link                     Neighbours (neighbours.rs)
        the zone one plays in             zone ──> Link, Link, …
                 └── one anchor: near ring, far ring ──┘
                                │ poll
                                ▼
       deaths ──> one snapshot of all links ──> samples, each with its zone's clock
```

| Part | Notes |
|---|---|
| `Link` | One connection to one database: its flags, the subscription to `config`, `zone` and `tombstone`, the one to the cells around the anchor, the ping, and its `NetClock`. The own zone and a neighbour are the same type, so that a handoff can swap them |
| `Neighbours` | Opens a link when a cell of the zone's area is within one cell of the anchor, and closes it when none is within two. `DbConnection::build` blocks, so it runs on another thread. A link that ends is opened again after 1, 2, 4 and then 8 s |
| What makes a link count | Protocol, world hash and every `zone` row are those of the own zone, and `config` names the zone and the database that were expected. One that does not match stays open, shows nothing, and counts once it matches |
| The runtime | One for all connections of a process, with four threads (`link::runtime`) |
| `NetEvent::Neighbour` | Opened, closed or lost. Nothing that happens to a neighbour ends the session, or touches the stored login |

**Time.** What a row says about time is by the clock of its zone: `SpacetimeNetClient::clock(zone)`. The game takes it for the poses of
others, for bolts, and for the cast bar of a target. The HUD has a clock for each zone that only goes forward.

**Casts** go to the own zone, also at somebody in another one: see Fighting over a Border below.

## Handing a Player Over (M17.4)

`server/game_module/src/handoff.rs` has the server's side, `game_shared/src/border.rs` the walls, and `client.rs` and
`neighbours.rs` in `game_client_net` the client's. Why it is so is in ADR 0006, decisions 1 to 6; who may do what, in the identity
contract, §§ 4.5, 5 and 6.

```
      old zone                          new zone                       client
 move_tick: 4 m outside
   transit row, no session
   admit_outbox ───── admit_player ──> all rows, `handoffs` + 1
                                       admitted, arrival ────────────> the row with the most handoffs
   on_admit_result <───── result ─────                                 is in the new zone: links swap
     committed: rows go, moved_to                       <── take_over ─ with the inputs without an answer
     refused: transit goes, arrival    ──────────────────────────────> take_over in the old zone
```

| Part | Notes |
|---|---|
| `Place` (`game_shared`) | Where a position is for one zone: own cells, margin, whose cell. `hold` keeps a horizontal move behind a wall, `crossing` says to which zone it leads. `motion::step_within` asks it inside the step; a world of one zone has no `Place` |
| `border`, `neighbour_state`, `report_outbox` | Each second a zone tells its neighbours for how many players it has room, and its oldest open transfer. Silent for 2 s, full, or of another world: closed, and `border.state` says which (M17.5) |
| `crossing` | Which neighbours the player's client is connected to (`connected_to`). To others the border is closed for them |
| `transit` and `go_offline` | Whoever is let go is not in `held_intent`, so no loop about players meets them, and a restart does not list them again |
| `Traveller` | Goes as bytes with a version, so a new field changes neither the call nor the outbox. A zone that does not know the version refuses, and the player stays |
| `ask_outbox` | For a `transit` row without a call, because the reducer for its result failed. Only the answer "unknown transfer" rolls back |
| `handoff_log` | What happened to each transfer, in both zones, for the audit. Kept for an hour of ticks |
| `src/neighbour/` | Generated: the module's bindings to another copy of itself |
| `NetEvent::ZoneChanged` | The client plays in another zone now. The game finds its player's new row by the actor, in the next snapshot |

## Crossing Without Noticing (M17.5)

What a client does so that neither its player nor anybody who watches notices a handoff.

```
  Links ── rows of all zones ──> Sight ── one row for each player ──> Replication ──> proxies
    └── border, connections ──> Walls ──> Prediction (each step, predicted or replayed)
```

| Part | Notes |
|---|---|
| `border::Walls` (`game_shared`) | The borders of a zone as they are for one player: its `Place`, and which neighbours are open. `SpacetimeNetClient::pump_walls` works them out by the server's rule (the border is open, and the client is connected), ahead of the server by the time that the call needs which tells it of a connection. In transit they stay as they were |
| `Prediction::set_walls` | After `poll` and before the frame's answers are handled. A handoff resets nothing: `epoch` and the numbers of the inputs go on |
| Inputs after a handoff | Go to the new zone right behind `take_over`, before its session row is back. `take_over` names the connected zones too: the inputs may lead over the next border at once |
| `Sight` (`game_client_net/src/sight.rs`) | One row for each player: the most `handoffs`, then full before far. An older row does not count again when the newer one goes. Somebody last seen within 10 m of a border whose row goes without a tombstone stays for up to 5 s, until the next zone has them |
| `Replication` | A new row with the same `generation` changes what the proxy shows, and not the proxy. `InterpBuffer::walking_on` starts anew from the pose on the screen, in the time of the new zone |
| `held_back`, `HudState.notice` | Which border holds the player and why, and why a login or a session ended. Drawn by `hud::notice` |
| The own connection | Is opened on a thread, like those to neighbours, so a server that never answers does not stop the game. After 15 s it ends with `DisconnectReason::NoAnswer` |

`game_client_net/tests/crossing.rs` has the real prediction at 60 frames a second, with a relay in `tests/common` for the delay.

## Fighting over a Border (M17.6)

Why it is so is in ADR 0006, decision 9. The server's part has five files, in `server/game_module/src`. Read them in this order:

| File | What is in it |
|---|---|
| `targets.rs` | Who can be hit here, and what damage and a new life do to them |
| `across.rs` | Where a target is, and the calls between zones. It gives what comes in to the next three |
| `hits.rs` | Whom an attack has hit, and Novas |
| `flights.rs` | Projectiles: their steps, and the copies that other zones fly |
| `attacks.rs` | Abilities: who may cast what at whom. Its `move_tick` moves the projectiles, then ends the casts that are due, then sends what there is to tell |

```
 caster's zone                                    target's zone
   cast_ability: the caster, the cost
     target here: hits, or flies
     elsewhere, or a Nova near a border:
       attack_queue
   move_tick, at its end
       attack_outbox ─── attacks_from_neighbour ──> range and sight, then hits, or flies here
                         one call a tick and          target gone on: attack_queue, to the next zone
                         neighbour, for all attacks
   a bolt near a border <── a copy, and its end ──> the same bolt, step for step
```

| Part | Notes |
|---|---|
| `Target` | Who (`character_id`, or the `entity_id` of an NPC), which life, and the zone whose row the client shows. `across::find` says whether they are here, in which zone to ask, that they have just left, or that nobody knows (`Where`) |
| `Attack` | `Aimed` (Strike, and a Firebolt before its launch), `Nova` and `Shot` (a projectile, or its end). They are no tables, so that a new column changes nothing between zones. Goes as bytes with a version. With it go the numbers of the caster's zone and where the caster stood |
| `projectile`, `flight` | What clients draw, and what zones know of a bolt: its start, its damage, who has a copy, how it ended. Kept after the end, so that a late copy does not fly again |
| `game_shared::combat::steps_flown` | Which step of 50 ms a bolt has done. The same place in every zone, however late its tick is |
| `recent_hit`, `recent_nova` | With whom an attack that is in several zones is done, and what somebody who just arrived may still be hit by (`catch_up`) |
| `handoff::in_transit_to` | Whether the call for somebody in transit is still under way. Until it is not, an attack at them waits in `attack_queue` |
| `attack_counts` | How many calls, attacks and hits there were, for `server-gate fight-100` |
| `Flights` (`game_client_net/src/flights.rs`) | One row for each bolt: that of the zone that owns the place where it is |

An attack that took more than 1 s to get to its target is dropped: then the border is as good as closed.

## Streamed Worlds and Terrain (M16.8)

A scene with a file `world/<scene name>.world.ron` streams its cells of 64 m. ADR 0007 has the reasons.

| Part | Where | What it does |
|---|---|---|
| World manifest | `game_shared::world_manifest` | Lists the sectors with their files, the cells with zone and id, zones, spawn points, the kinds of prop and where their lists are |
| Heights | `game_shared::terrain` | `Sector` is one `.heights` file, wherever the manifest says; `Terrain` is all of a world, and finds a height or the grid of a cell in it |
| Lists of props | `game_shared::props` | A `PropKind` in the manifest is a mesh, a material and maybe a mesh to collide with. A `.props` file is a list of places, 28 bytes for each prop, which is no entity: one list for the large ones of the world, one for the small ones of each sector |
| Sculpting | `game_shared::brush`, `game_shared::sculpt` | What the brush does to the heights: pure code, the same bits on every system. A `Stroke` keeps the ground of its start and gives a `HeightChange`, which knows the cells whose collision changes. |
| Paint | `game_shared::paint`, `game_shared::painting` | Up to four materials for a world, and how much of each is at every metre: `PaintList` is `world/<scene>.paint.ron`, `Weights` and `Far` are the two files of a painted sector. `PaintStroke` is what the brush does to them, in whole numbers |
| Unsaved ground | `engine/src/engine/editor/ground_edits.rs`, `paint_edits.rs` | The heights and the paint as the open scene has them, and as the files have them. `SculptCommand` and `PaintCommand` are a stroke in the undo history, `MaterialsCommand` a change in the list of materials |
| Landscape mode | `engine/src/engine/editor/sculpt_mode.rs`, `landscape_crusty.rs` | The settings of the brush, its circles, and what the mouse did with it in a frame (`BrushInput`); its half of the Inspector. `App::sculpt` gives that to the stroke, of heights or of paint. On only while the world is selected and nothing plays |
| Collision | `crates/cook/src/collision` | Copies each cell's heights into its `.ccol`, beside the triangles of what stands there, entities and props. Two sectors that disagree along their edge are an error |
| Heights and meshes | `engine/src/engine/world/ground.rs` | `load_world` reads all heights of the world at the start, measures how far each level of each mesh is off them, and keeps both. `Ground::mesh` makes the mesh of a cell or a sector, with three coarser levels and skirts |
| Sectors | `engine/src/engine/world/sectors.rs` | What draws the ground of each sector: its own mesh, or near the camera those of its 16 cells. They change places in one frame, once all 16 are loaded |
| Who is near | `engine/src/engine/world/near.rs` | Within 512 m, or where the sector's own mesh would be off by more than the camera or a cascade allows. 64 m farther out it is far again |
| Props | `engine/src/engine/world/props.rs` | Which pages of the `PropArena` show: the large ones of the world always, the small ones of a sector while it is near. A page that has come once stays on the GPU |
| Painted ground | `engine/src/engine/world/paint.rs`, `engine/src/engine/rendering/3d/ground_paint.rs` | Which weights are on the GPU, and their pages in one buffer. See below |
| Workers | `engine/src/engine/world/lifecycle.rs` | One to four threads make the cells' meshes, fill their upload buffers, and read collision, lists of props and weights. The main thread gives the meshes their places and spawns the entities within a budget |

`WorldStreamer::set_heights` gives a world other heights while it is drawn (`engine/src/engine/world/changes.rs`). A worker measures the sectors that
are others and makes every mesh that reads one of the heights or hangs a deeper skirt; then all of them take their places in one frame, and the
picks and the streaming use the new ground from there on. Heights that are set meanwhile come after that, in one step however many they were. A cell
that was made from the old ground and touches the new one is made again. If the GPU has no room, all stays as it was,
and two seconds later it is tried again.

**The scene has the ground, and the streamer shows it.** `GroundEdits` is a part of the document, beside the order of the objects (`Roots`). So it stays when the tab goes
to the back and when the game stops. A stroke, an undo and a redo change only that; once a frame `App::update_world_streaming` gives the streamer what is new. When the
files are read again, after a cook or with the tab, the sectors that are not saved are laid over them, and the user is told if somebody else has changed those. A save reads the
sectors around them again first, then writes those that differ from their files, the mark `sculpted` and the scene, all or none. If one of those cannot be read, or the world
has other sectors now, the objects alone are saved, and the user is told. Unsaved ground is never dropped: a sector that the world does not list any more stays in the
document until the list has it again or an undo takes the edits back, and a copy that does not fit the world is not restored but kept. The copy for a crash has the sectors behind the text of the scene.

**Paint is a file of its own, and only the picture needs it.** Neither the cook of collision nor the server reads it. A world without a list is drawn as before, each sector
with the material of its heights. With one, every sector is drawn with the list, and a sector that is not in it has all of the first material. The weights of all sectors with 4 m
and more between two texels are on the GPU as long as the world is there (23 KB each). Those with 1 and 2 m (331 KB) have one of 48 pages while the camera is within 512 m, by the
distance alone: the mesh of a sector and those of its cells name the same pages, so nothing changes when they switch. From 240 m to 480 m the shader goes over to the coarse ones,
so a page is not missed before it comes. The two free words of `InstanceData` say which pages a piece of ground has, or that it is not painted. A page is never written while a
frame may read it: new weights get another page, and the sectors of a stroke change in one frame, up to 128 at once. `WorldStreamer::set_paint` gives a world other paint.

`PaintEdits` reads the weights of a sector once the brush or an undo comes there. If that fails, the stroke does nothing and the user is told. Before a save it reads the list
again: sectors that somebody else painted are theirs unless they are changed here too, and with other materials on disk nothing is saved over them. The first list takes the
place of the material that all sectors have, so all of them are read again before that save. A save after nothing but strokes and changes of materials does not write the scene
(`CommandHistory::has_saved_objects`), and no cell is cooked because of paint. The copy for a crash has only the weights that differ from the files.

Rapier knows neither the ground nor the cooked collision. While a scene plays, `PhysicsWorld::lay_ground` puts the triangles of the cells
around each body that can fall under it, from the heights of now: so one walks on a hill that nobody has saved or cooked.

A piece of ground's entity stands at its corner, and its mesh begins there. The mesh has no file: its name in the
`MeshManager` starts with `__terrain__/`. Who needs its triangles on the CPU, as a click in the editor does, asks `LoadedWorld::ground_model`.

All sectors' meshes are made in the first update of a world and stay, so the ground reaches to the horizon from the first frame on, and a
cell that is late or fails is coarse, never a hole. What to load is decided from the frame's **views**: `render_loop::streaming_views` gives the
camera and the cascades as the renderer will have them. Collision has its own ring around the player and goes first. Then come the sectors, the nearest first, and of each its
cells and then its small props: the ground of a sector does not wait for its props, and the props of the nearest do not wait for all ground. The meshes and the arena of the props are made in the first update, too. Their materials have no entity that names them, so whoever draws the world hands
`WorldStreamer::prop_materials` to `resolve_materials` in every frame, and puts `WorldStreamer::frame_props` into the packet.

The cull chooses a level of the ground for each piece and view as for any mesh, but the camera's is off by at most half a pixel (`Detail::of_ground`).

### The big world and the flight over it (M16.9)

M16's gate is measured in a world of 128 × 128 cells that nobody commits: `cargo xtask big-world` makes it.

| Part | Where | What it does |
|---|---|---|
| Generator | `tools/big_world` | Heights, materials, prop meshes and the places of the props from a seed, as a project of its own in `<target>/big-world`; then the cook and the pak |
| The path | `engine/src/engine/world/flight.rs` | The camera at a second of the path, from the heights of the world |
| What is missing | `engine/src/engine/world/detail.rs` | Which parts of the 5 × 5 cells around the camera a frame does not have: its ground from the list of what is drawn, its textures from the material table, its collision from the store, its sector's props from the packet and their textures from the material table. The streamer is not asked. `uncovered` finds the ground that nothing draws, or that is drawn twice, in the whole world |
| `cargo xtask fly --headless` | `--flight`, `game_client/src/headless.rs` | 535 frames that wait for everything, or with `--slow` get it later. `tools/xtask/src/fly.rs` holds each to the gate: calls, triangles, memory, missing cells, holes |
| `cargo xtask fly` | `--fly`, `game_client/src/fly.rs` | The path in a window by the clock, with a release build. It waits for the start and then for nothing |
| The count | `tools/big_world/src/count.rs`, a test | Triangles, calls and geometry blocks along the path by the rules of M16.10 to M16.12, before they are built |

### The reference for indirect light (M20.1)

Hearth, the indirect light of M20, is held against a path tracer on the CPU. Nothing of it runs in a game yet.

| Part | Where | What it does |
|---|---|---|
| The tracer | `crates/light_trace` | `Tree` over triangles with a colour each; `direct`, `indirect` and `reference` for points and a `Light` (a sky, a sun, lamps); `points`, spread evenly over what is not covered |
| What light meets | `engine/src/engine/world/still.rs` | `read(files, scene, cells)`: visible meshes without bones on entities with `StaticCollision` or a static body; of the cells the ground with its paint, and the props |
| A surface's colour | `read_material`, and `mean` in a cooked texture | The mean of the texture times the material's factor, and none of it where it is metal |
| The sky | `Atmosphere::onto_surfaces` | What a surface gets from a direction; the same as `from_around` in `sky_light.glsl` |
| What the frame says | `deferred/light_at_points.comp` with `deferred_renderer/tests/points.rs` | Calls the lighting pass's own `sun_shadow` and `indirect_light` at points, and gives floats |
| The comparison | `deferred_renderer/tests/light.rs` | The scenes `closed_rooms`, `window_room` and `houses` at the five hours of the gate |
| The village | `tools/big_world/src/village.rs` | 1,053 houses as entities in the middle 9 × 9 cells, for the times and the memory |

### Probes: where they are and what they see (M20.5)

`crates/hearth` works out what Hearth's probes need, cell by cell, on any thread. It knows nothing of the engine. [ADR 0009](adr/0009-hearth-indirect-light.md) has the reasons.

| Step | Where | What it does |
|---|---|---|
| The tree | `tree.rs` | Four boxes and four triangles at a time, in `f32`, watertight: 4 to 5 million rays each second on one thread. `light_trace::Tree` is the exact one that it is held against |
| What is around | `scene.rs` | A `Part` is what one cell has of what is built, of the ground or of props, with its corners where they are in the world. `Scene::around(cell, FAR)` gives the parts within 192 m of a cell, which is all that its result depends on. What is closed is known by its edges: a probe inside of it goes. So does one under the ground, unless it is in a room there |
| Where probes stand | `places.rs` | `Columns` has the ground and the top of what is built for each square metre; `Sites` the probes, in blocks of 4 × 4 × 4 m, and which cubes of 1, 2 or 4 m they are the corners of |
| What they see | `capture.rs` | `Probes::new`: 64 directions, 8 bytes each. Given what the cell had before, it only looks for new places. `sun` at one place for each direction, or at about eight; `seen_by` says by a ray which of the eight probes around a place see it, and `look_again` does it once more where probes changed |
| How dense | `Apart::of`, `pool.rs` | By the distance to the camera. `share_out` takes probes from the farthest cells when the pool is short |

A probe belongs to the cell that it stands in. The probes at its first two sides are also the corners of the last cubes of the cell before, which can be closer. So they are always 1 m apart around what is built, and no cell has to know how dense another one is.

### Light from the probes (M20.6)

Tests draw with them so far. The game gives `DeferredRenderer::render` no list of cells, and its pictures are those from before.

| Step | Where | What it does |
|---|---|---|
| From a scene to cells | `engine/src/engine/world/probes.rs` | `scene_of(&Still)`, and `capture` for cells with their density, by all threads. Each gives a `hearth::Packed`: a table of blocks, their records, the places, and what each probe sees |
| The pool | `deferred/hearth_pass.rs` | Fixed buffers for 262,144 probes and 2,097,152 words of tables and records, which are there only while a frame has a list of cells. `plan` compares the list with that of the last frame that the GPU got, and says what to copy and what to light. Only `submitted` makes that the state to go on from |
| Lighting them | `hearth_light.comp`, the graph's pass `hearth`, between the sky and the lighting | A sixteenth of the pool in each frame, in turn, and 16 rounds at once where probes are new. Each round is written beside the pool and copied in after |
| Reading them | `hearth.glsl`, called by `indirect_light` | The eight around a place, without those that do not see it. 1, 2 and 4 m pass into each other, and into the sky's light outside of all of them |
| The tests | `deferred_renderer/tests/hearth_light.rs` | Closed rooms, the room with a window, the houses and lines over the floor against the tracer; a lost frame, a place used again, another window size |

**How a place finds its probes.** A grid of 64 × 64 cells goes around: a cell has the entry at the rest of its place, which says which cell it is, and where its table starts. The table has the blocks of 4 m, and a block's record the number of its first probe, a bit for each place, for each filled cube, and for each corner that is inside of such. All of it is in the frame's own descriptor set, as the lighting pass has all four that Vulkan guarantees.

**Where two densities meet.** A corner counts as inside when all eight cubes around it are filled, and the share of the closer probes goes from corner to corner. Of the 1 m probes a corner counts half when one beside it is not inside, so they pass over two metres. The cubes are filled a column of them around what is built, so a wall does not stand at the edge. Only at the side of a cell next to one with 4 m probes it can, which is 128 m from the camera.

### What a cell can carry (M16)

For whoever fills cells with more: navigation and game content (M19), light probes (M20).

**The big world is the full load, not a sample.** Each of its 16,384 cells has terrain with a height every 2 m, 16 large props with collision and 64 small ones without, and
everything together stays within the limits. `cargo xtask fly --headless` says for each frame how much is left:

| Of a frame, at the floor preset | The big world needs | Limit |
|---|---|---|
| Indirect calls, in five views | 35 | 45, as `fly` checks it (the gate allows 64) |
| Triangles, in five views | 2.3 million | 3 million |
| GPU memory | 0.74 GB | 3 GB |
| Process memory | 1.65 GB | 6 GB |

**What costs what:**
- **A call is a geometry block of 28 MiB in one view,** whether the view sees something of it or not. So it is the variety of meshes that counts, not how many instances there are.
- **Triangles come from the props.** A mesh without good levels of detail costs more than a hundred others.
- **Some things are always loaded, for the whole world:** the heights of 16,384 cells, their 262,144 large props, and a mesh for each of the 1,024 sectors. Data that is needed only near the camera does not belong there.
- **The main thread has 2 ms for streaming in the worst frame.** Reading and building is the workers' (`lifecycle.rs`); the main thread hands over what is finished.

**Something new for each cell** (a navmesh, probes) has to follow these rules:
- It is **made by a rule** of the cook (`crates/rules`), which names every file that it reads. Collision is one rule for a whole scene that writes only the cells that came out different. A height on an edge is in
  up to four cells, and a navmesh or a probe reads its neighbours too: all of them are made again.
- It is **read through `asset_source`**, which finds it in the folder or in the pak, and never the whole pak.
- It is **asked for by the streamer's rings** and may come late. The picture shows something coarser until then, never a hole; the game waits for what it stands on.
- `detail.rs` learns **how a frame lacks it**, so that `fly` names the cell and the frame.
- What the server needs too lives in `game_shared` and passes the wasm32 check.

## Future Architecture Plans

See `docs/roadmap/ROADMAP.md`. Architecture-level items still open:

- Parallel system execution (Task 58) — when a profile asks for it; systems share the world and declare structural work since M12.6
- Stripping plugins from exports (no milestone)
- Multi-window viewport (second swapchain through the render-thread contract, Task 58.5)
