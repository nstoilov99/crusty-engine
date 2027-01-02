# Rust Game Engine - Knowledge Base

This document contains conventions, patterns, common gotchas, and tribal knowledge for working with the engine.

## Coordinate System (Critical)

### The Golden Rule

**Everything is Z-up, from game logic to shaders. There is no second set of axes.**

```
      Z (Up/Blue)
      |
      |
      +------ Y (Right/Green)
     /
    X (Forward/Red)
```

Meshes, skeletons and clips are turned into these axes once, when they load.
After that a position means the same thing everywhere.

### These Axes Are Left-Handed (CRU-97)

- **X × Y points up, and yet Y is on the right.** glam's formulas do not care,
  but every picture of a right-handed world does. `forward × up` points **left**;
  right is `up × forward` (`camera::right_of`).
- **Build a view with `camera::look_at` or `camera::view_matrix`.** glam's `look_at_rh` and `look_to_rh`
  give a mirrored picture. View space is the usual one (X right, Y up, Z towards
  the viewer), so projections stay right-handed (`perspective_rh`).
- **A front face is counter-clockwise on the screen, as in glTF.** Computed in the
  game's axes, `(b - a).cross(c - a)` of such a triangle points **into** the mesh. The engine's own
  shapes and the ground have it, too: `the_primitives_face_outwards` and `what_is_drawn_is_what_collides` check it.
- **The colour in a `.mesh` file is not drawn.** A mesh without a material in its `.import` file or on its
  entity is white. The ground of a streamed world has the material that its sectors name.
- **`Vertex3D::tangent.w` is −1 where a glTF file says +1**, because the bitangent
  is `cross(normal, tangent) * w` and a cross product turns in a mirror.
- **What faced +Z in a glTF or Mixamo file faces −X in the engine.** That is the
  default aim axis of a look-at chain (`IK_AXIS_DEFAULT`). An aim axis that a graph
  from before CRU-97 names itself has to be turned by hand: `(x, y, z)` becomes
  `(-z, x, y)`.

### Old `.mesh` and `.anim` Files

Version 3 of both holds the game's axes. Older files are Y-up and are converted
when they load, so they need no re-import. Version 4 of `.mesh` adds the coarser levels;
for an older file they are made each time it loads, which takes about a second for
10,000 triangles.

### Rotate a `Transform` With `math::exact_rot` (M12.3)

- **For a `Transform`'s rotation use `exact_rot::{rotate, quat_mul,
  quat_to_mat3, euler_angles_zyx}`, not `q * v`, `a * b`, `Mat4::from_quat`
  or `to_euler`:** world matrices, the camera, a character's heading, cooked
  collision and the Inspector. glam's formulas round differently. For a
  quaternion that is not of unit length the results differ altogether:
  `quat_to_mat3` scales by the squared length and glam's matrix does not.
  Nothing normalizes what scenes, prefabs and graph scripts hold.
- **Animation is the exception:** sampling, skinning and IK use glam's
  formulas. Their goldens were made that way, so do not "fix" them.
- **What notices a mistake:** the goldens, which have no tolerance, on what is
  drawn. Nothing does for cooked collision or a number that is saved or shown.
- **"To the last bit" holds on x86-64.** On ARM, glam's matrix product rounds
  differently, so goldens and cooked collision would too.
- **`v.normalize()` rounds differently from `v / v.length()`** (it multiplies
  by the reciprocal). The light direction is computed the second way.
- **Matrix products, `transpose`, `dot`, `cross`, `length` and
  `Quat::from_axis_angle(Vec3::Z, a)` are safe.** `Quat::from_rotation_z(a)`
  writes +0 where the other writes -0, which shows in a saved scene.

## ECS Patterns

### Components Are Data Only

```rust
// GOOD: Plain data struct
pub struct Health {
    pub current: f32,
    pub max: f32,
}

// BAD: Logic in component
impl Health {
    pub fn take_damage(&mut self, amount: f32) { ... }  // Don't do this
}
```

### Systems Are Stateless Functions

```rust
// GOOD: System function
pub fn damage_system(world: &World, delta: f32) {
    for (id, (health, damage)) in world.query::<(&mut Health, &Damage)>().iter() {
        health.current -= damage.amount * delta;
    }
}

// ACCEPTABLE: System struct for configuration
pub struct DamageSystem {
    pub damage_multiplier: f32,
}

impl System for DamageSystem {
    fn run(&mut self, world: &World, resources: &mut Resources, commands: &mut CommandBuffer) {
        // Use self.damage_multiplier
    }
}
```

`query()` checks its borrows at run time. Inside a loop over
`query::<(&mut Transform, &Player)>()`, a `world.get::<&Transform>(other)`
panics when `other` is in an archetype the loop visits (any entity with both
components), and works when it is not. Read what you need before the loop, or
take it into the query.

### Querying Patterns

```rust
// Single component
for (id, transform) in world.query::<&Transform>().iter() { }

// Multiple components
for (id, (transform, mesh)) in world.query::<(&Transform, &MeshRenderer)>().iter() { }

// Optional component
for (id, (transform, mesh_opt)) in world.query::<(&Transform, Option<&MeshRenderer>)>().iter() {
    if let Some(mesh) = mesh_opt { }
}

// Mutable access
for (id, transform) in world.query::<&mut Transform>().iter() { }

// Exclude component
for (id, transform) in world.query::<&Transform>()
    .without::<&Static>()
    .iter() { }
```

### Hierarchy Traversal

```rust
// Get world transform (handles parent chain)
let world_transform = hierarchy::get_world_transform(world, entity);

// Iterate children
if let Ok(children) = world.get::<&Children>(parent) {
    for child in &children.0 {
        // Process child
    }
}

// Set parent
hierarchy::set_parent(world, child, Some(parent));
```

## Rendering Patterns

### Mesh Management

```rust
// Load mesh once, reuse index
let mesh_index = mesh_manager.add_mesh(gpu_mesh);

// Reference in component
entity.insert(MeshRenderer {
    mesh_index,
    material_paths: vec!["materials/brick.material".into()],
    ..Default::default()
});
```

### Material Setup

An entity names a `.material` or `.matinst` by path. `asset_resolve` loads it
into the `MaterialStore`, and the frame's instances carry the index.

```rust
store.insert("materials/red.material", Some(material), files); // `files` it was read from
store.want("materials/red.material");           // in every frame, or it leaves
store.update()?;                                // a new table, if anything changed
let index = store.index("materials/red.material"); // only for the table of now
let table = store.table().clone();              // goes in the packet with the indices
```

### Light Direction Convention

```rust
// Direction points FROM light TO scene (like sun rays)
let sun = DirectionalLight {
    direction: Vec3::new(0.5, -0.5, -1.0).normalize(),
    color: Vec3::new(1.0, 0.98, 0.95),
    intensity: 2.0,
};
```

With a `Sky` in the scene the hour sets it instead: the sun rises at +Y at 6, is highest at
12, leaning towards -X, and sets at -Y at 18.

### The Scene's Depth Is Reversed (M14.2)

- **1 is the near plane, 0 the far one,** and the buffer is cleared to 0. A pass
  that tests against it takes `SCENE_DEPTH_NEARER` (`rendering/common`), never
  `CompareOp::Less`;
  `DepthState::simple()` is `Less`. A depth bias that pushes away is negative.
- **Every camera that draws the scene uses `camera::scene_projection`.** With
  the default planes (0.1 and 1,000 m), a step of the old depth was 15 cm at 500 m, and
  far boxes were drawn over nearer ones.
- **In a shader** greater is nearer, and the distance along the view is
  `near * far / (near + (far - near) * depth)`.
- **Not reversed,** because nothing else reads their depth: the shadow map, the
  thumbnails and the mesh, animation and blend-space previews. The transform
  gizmo has no depth buffer and its library wants a usual projection.

### Positions in Shaders Are Relative to the Camera (M14.2, M16.6)

- **16 km from the origin an `f32` steps by 1 mm,** and from 16,384 m on by 2. The picture
  has to be the same there: `reference_16km` holds a close-up against that at the origin,
  and `greybox_sunset_16km` a streamed world.

- **There is no position target.** `relative_position` in
  `frame_uniforms.glsl` rebuilds the position from depth, in world axes around the
  camera. A pass that needs the world's coordinates adds
  `frame.camera_position` last, and knows that a float steps by 0.25 mm at
  4 km.
- **Subtract the camera from the instance's position first,** before anything
  else is added, as `relative_from_model` in the same file does. The difference
  of two numbers that are near each other is exact;
  `view_projection * world_position` is not. So no view matrix has the camera's position in it
  (`CameraView::camera_from_relative`; the editor's has what `position` lacks of the exact place, less than
  a millimetre), and a frustum is one around the camera: subtract the
  camera's position before asking it.
- **A camera has a direction, not a target.** Worked out from two places 16 km away, it
  jumps by a pixel when the camera turns slowly.
- **Particles are simulated relative to their emitter,** for a slow one moves by less than
  a millimetre in a frame. When the emitter moves, `plankton_simulate.comp` takes the way
  it went off those in the air, so that they stay where they are in the world.
- **The gizmo's library computes around the place that the camera had when the drag
  began** (`Drag::origin`).
- **Keep the skinned position's `w`.** It is the sum of the joint weights, which
  need not be 1 in a mesh file, and 0 for a vertex without any. The perspective
  divide takes it out; `vec4(position.xyz, 1.0)` moves the vertex.
- **Depth 0 means that nothing was drawn.** Ask for it before using the position,
  which is at the far plane or at infinity there.
- **Compare distances in metres, not stored depth.** A step of stored depth is a
  millimetre near the camera and metres far away, so no single bias fits.
  `dot(ahead, relative_position(…))` in `ssao.frag` is the distance along the view.
- **A floor seen at a low angle is metres nearer in the next pixel.** A bias along
  the view cannot tell that from a step, so SSAO asks how far something rises out of
  the plane through the pixel.
- **A pixel has two normals** (`normals.glsl`): `xy` of the target is the one that the
  normal map bends, for what light does on the surface, and `zw` the surface's own, for
  where the surface is. Where a shadow is looked up, or what rises above a surface, goes
  by the second. With the first, a map that tilts a flat floor by 30° can take a third
  of the sun from it, and darkens it like a corner.
- **The sun's shadow has four cascades** (`shadow::cascades_around`): cubes around the
  camera, 40 to 1,080 m wide, each a layer of 2,048² and a view of the cull. A point
  takes the smallest cube that holds it and fades into the next over 128 texels
  (`shadow_cascades.glsl`). The sizes are in the quality preset. The debug view
  `cascades` colours them.
- **No `textureGrad` in a pass over the whole picture.** 25 of them for each pixel
  took 1.4 ms on the RTX 5080, and 16 plain `texture` reads take 0.013 ms for the
  same shadow. Lavapipe does not show it: measure on a real GPU.
- **A cube moves in whole texels** of a grid anchored at the world's origin, across
  the light and along it, so the shadows of still things do not swim when the
  camera moves. Two images compare only when their offset is a whole number of texels
  along all three axes of the light. By default a texel is three of the cascade
  before, so the largest, 0.527 m, serves them all. `reference_ssao_4km` hits it to
  0.1 mm along each of them. It needs another offset when the scene's sun moves:
  with the one for the old sun, twice as many pixels differ.
- **Characters are drawn into all four cubes,** which hold each other, so an outer one
  draws a coarse mesh of them (`shadow_mesh.rs`): vertices that share a third of a texel
  and hang on their bones alike become one of them. The character of the locomotion demo has 49,000
  triangles in the first cube, and about 14,000, 2,400 and 300 in the others.
  The levels are made for the default `cascade_sizes`; other sizes get the next finer
  one that fits.
- **A caster more than 1,000 m past a cube towards the sun casts no shadow**
  (`shadow::CASTER_REACH`).
- **The shadow passes draw both sides of a triangle.** The engine's own shapes and the ground are the right way
  round since CRU-150, but an open mesh or a thin wall from a file may show the light its back.
- **`cast_shadows` and `receive_shadows` of a `MeshRenderer`** are bits of its
  instances. The cull leaves out of a cascade what does not cast; what does not
  receive writes 0 to the blue of the material target, and the lighting skips the
  shadow there. An object that does not receive shows no shadow of its own either.
- **`shadow_normal_offset` counts in texels.** The shadow is looked up that far off
  the surface, times the sine of the angle between its normal and the sun; the
  rasterizer's slope bias does the rest. Below 4 a slope at 45° to the map's axes
  shades itself. Things thinner than that, 8 cm near the camera, lose their shadow
  where the sun is low.
- **A known fault of that offset.** At the foot of a lit wall the filter reaches into
  the wall, so the floor gets about a quarter less sun within 4 texels.
- **Test shadows through `Probe`** (`deferred_renderer/tests/shadow.rs`): it asks the lighting
  shader's own function about a list of points, without pixels.
- **Every light ends at exactly zero** at its radius, and a spot light at its outer angle.
  Leaving out a light that does not reach a pixel must change nothing; a new falloff
  has to keep that. The test in `deferred_renderer/tests/local_lights.rs` has its own copy of
  the formula.
- **The order of the lights is part of the picture:** their sum is rounded. It follows
  the entities and not the camera.
- **The uniforms are in `frame_uniforms.glsl`,** which a shader includes after it
  defines `FRAME_SET` and `FRAME_BINDING`. Rust uses the struct that
  `vulkano_shaders` generates from it, so there is no second copy. A pass that
  reads the lights and their clusters too includes `local_lights.glsl` after it.
  `FrameSetRing::sets` fills in what the pass's layout has.
- **The lighting pass binds four descriptor sets, as many as Vulkan guarantees**
  (`maxBoundDescriptorSets`): the G-buffer, the shadow map, SSAO, and the frame's
  data with the lights and clusters (`lighting.frag`). A new buffer goes into one of
  those sets, as a binding; a fifth set works on the RTX 5080 and fails on a card
  that has only the guaranteed four.

### Shaders Are Compiled Ahead of Time (M16.13)

`cargo xtask shaders` compiles each `.vert`, `.frag` and `.comp` under
`rendering/shaders` to `shaders/spirv/<file>.spv`, which is in Git. The build
only reads those, through `vulkano_shaders::shader! { bytes: … }`, so it needs
no shader compiler.

- **Run it after every change to GLSL,** also to a file that others include.
  The build does not notice that a compiled file is old. A test of `xtask` does
  on every system, by the fingerprints in `spirv/sources.txt`, and `cargo xtask
  shaders --check`, a step of the Linux gate, compiles again and compares.
- **The version of `glslc` is pinned** (`glslc::PINNED`, Ubuntu 24.04's
  package), for another one writes other code. With another, as that of the
  Vulkan SDK on Windows, the command works and says so: good to try a change
  with, but what is committed comes from the pinned one.
- **After a merge with a conflict in `spirv/`** take either side and run the
  command: the file follows from the GLSL.
- File names are the names of the compiled files, so two folders cannot have a
  shader of the same name. A file that is only included ends in `.glsl`.
- `crates/vulkano-shaders` is the crate from crates.io without its compiler
  (its README says when it can go).

### Shader Reload Reaches the Render Thread's Pipelines (M14.4)

The editor recompiles the G-buffer and the lighting shaders when their files
change; the other passes need a build.

- There is one `DeferredRenderer`, on the render thread. The main thread gets
  its `Arc<PipelineRegistry>` with `RenderEvent::RenderThreadReady`, builds the
  new pipeline and puts it in; the next frame recorded uses it.
- A shader with an error changes nothing: the last good pipeline draws on, and
  the message is in the Console.
- A rebuilt pipeline keeps the pass's layout, so a shader may stop using a
  binding, as when half of it is commented out. One that needs a new binding,
  or other vertex or instance data, needs a build.
- The files watched are those of the checkout the editor was **built** in
  (`pipeline_registry::shader_dir`), not those of the current directory.
- It runs the `glslc` on the `PATH`, or else that of the Vulkan SDK
  (`VULKAN_SDK`), of any version. Without one the Console says what to install.
  A reload writes no `.spv`: `cargo xtask shaders` does.
- **A change to a file that passes share** (`frame_uniforms.glsl`,
  `local_lights.glsl`, `normals.glsl`, `sky.glsl`, `sky_light.glsl`, `props.glsl`) is refused with a message: the
  passes that are not reloaded would read the old layout.

## Editor Patterns

### Panel State

```rust
pub struct MyPanel {
    // Persistent UI state
    selected_index: usize,
    scroll_offset: f32,

    // NOT scene data - that goes in ECS
}

impl MyPanel {
    pub fn show(&mut self, ui: &mut egui::Ui, world: &mut World) {
        // Read/write ECS, update UI state
    }
}
```

### Points and Pixels

The editor lays out in points. `CrustyGui::request_scale` (the monitor's display scaling times the
user's UI scale, from `editor_scale` in `app.rs`) is the only place where they become pixels:

- **Never multiply a size by a scale in a panel.** The paint list is scaled as a whole, and text is
  shaped at its real pixel size. The `s = row_height / 22.0` factors still in the graph editor and
  a few other panels are leftovers from before this rule; they are always 1.0 and must not be
  copied.
- **Input arrives in points.** What comes from the window itself does not: `InputManager`,
  `Window::inner_position` and the `At(x, y)` of a replay are pixels. Cross with
  `CrustyGui::to_points` / `to_pixels` (`size_to_…` for a size), never by hand.
- **A click is a frame of its own.** `Context::begin_frame` hands on the input up to the next press,
  release or Tab, or up to the keys before one, and keeps the rest for the next frames, each of
  which it asks for. So one press decides whose keys come after it, and a field that is left is drawn
  before the release opens or hides something. What waits keeps its modifiers and its time, and later
  input does not join it, except after moves of the pointer. A test that sends a click in one batch
  draws as many frames as it has steps.
- **The window that the user left goes first.** `Event::LeaveText` takes the keyboard from a text field
  in its turn among the input. `App::settle_typing` draws the float windows that have one before the
  main window gets its next input, also a minimized one. While the main window has one they are drawn
  without their input (`hold_input`): not at all would reset the preview in one. Else a click in one
  window selects another object before the field of the other gave its number.
- **A key that hides a panel, saves or closes goes through `App::after_typing`,** and so does a new one:
  a field in what is hidden never takes what was typed in it.
- **An image rendered for a panel** (the viewport, a preview) takes its size from
  `Context::pixel_size(rect)`, or it is drawn at the wrong resolution. An icon is placed with
  `Context::snap_square`, so it is the same number of pixels wide wherever it lands.
- **A new scale waits for the mouse button.** `request_scale` keeps it and applies it at the next
  `layout` with no button held; otherwise the slider that sets it moves away from under the
  pointer. Float windows follow the UI scale the main window has applied, not the setting.

### Editing the scene (M18.1)

- **Only a command changes a saved field while editing.** `App::run_command` runs a `Command`
  (`editor/commands.rs`) on the `SceneDocument` (`editor/document.rs`: the world and the order of its
  roots), selects what is new and tells the console what failed. A panel gets `&World` and leaves
  its edits as `ChangeCommand`s for the app (`take_edits`).
- **An edit goes on until the mouse and the keyboard let go.** A panel says so with `holding`, after it
  has drawn: a click elsewhere takes the focus in that same frame. Whatever reads or leaves the
  scene calls `App::interrupt_edit` first.
- **A row can stand for several objects.** Give an edit to `edit_each` with what it does to a value, not
  the value for all: a new X, a flipped flag or a removed entry leaves each object the rest of its own.
  Lists and maps that differ have no rows, because their entries do not belong together.
- **The Inspector reads each selected object on every frame:** 0.3 ms for 100 of them, 3 ms for 1000 with
  four components each. What is added per object has to stay cheap.
- **An edit whose steps lead back to where it began is no entry,** and the scene stays saved.
- **Do not take a body out of the physics world for an edit.** `PhysicsWorld::follow` does it after
  each frame of the editor. A new setting of a body has to be in `Recipe`, or a change of it is not seen.
- **Whatever changes the scene from outside the Inspector calls `App::interrupt_edit` first.** The panel keeps a
  number that is typed, and a slider that is held, by the id of the object. Another scene can have
  one with the same id, and an undo leaves the slider held: both would write into what is there by then.
- **Code of the editor that writes a component says why it is no command.** `engine/tests/scene_writes.rs`
  finds `&mut World`, `hecs_mut()`, `get::<&mut …>` and the like in `editor/`, `plugins/` and
  `game_client/src`. A comment above the statement or the function, `// Not undone: …`, is the answer
  for what a graph that runs, physics or the renderer has. For what a file has, make a `ChangeCommand`.
- **A command holds ids (`Uuid`), never a `hecs::Entity`.** Undo of a delete, Stop and a tab that
  comes back all make new entities. The same goes for editor state that outlives a frame, such as
  open rows and a rename. `document::id_of` gives the id.
- **A command keeps what it takes away,** when it takes it, not when it is made: something else may
  have changed in between. So a redo leads back to the very state that may have been saved.
- **A command that fails changes nothing.** Check everything first, then write. Both stacks stay
  as they were.
- **The Hierarchy only asks.** It leaves `HierarchyRequest`s, and the app turns them into commands.
- **`SceneDocument::sync` runs each frame** and takes in what a graph, a plugin or the importer
  spawned or removed: it gives an id and a place at the end. An entity of the streamed ground gets
  neither, because it is not saved with the scene. When the number of ids changed, it also gives
  one of two objects with the same id another.
- **A copy is new entities, a restore is the same ones.** `copy_of` gives new ids and points every
  reference inside the copy at the copy, by the schema (`Type::entities`); `spawn_subtree` keeps the ids it is given.
  Paste and Duplicate hand it the result of `copy_of`, and Add that of `new_instance`. Both look at the ids of the scene:
  a run with a seed draws the ids of the last run again.
- **What the Inspector changes while playing has a history of its own** (`play_edits.rs`), which ends at Stop.
  `PlayEdits::edit` takes values alone (`is_of_values`). Physics makes a body only once, so an edit, an undo and a redo
  of a Transform, Rigid Body or Collider go through `physics::BeforeEdit` (`App::with_bodies`). What Keep
  writes is what the user asked for, made once more on the scene from before Play, and not what the world had at Stop:
  the game writes to the same components. It is never more than the button offered: numbers that were put back while
  playing are forgotten at Stop, and a row that is only different since then loses its check.
  A test of it has the game change the same component between the edits, and the scene change it between Stop and Keep.
- **Nothing done while playing enters the history of the scene** (`set_recording`), which outlives Play and
  Stop. Stop reads the snapshot before it touches the world. If that fails, the game is paused and
  the snapshot stays, and the scene cannot leave the front until it is back.
- **The gizmo moves one handle, and the selected entities follow it.** The library never sees them.
  The handle is in the middle of `Selection::topmost`, in the world; from where it was when the drag
  began `Held` works out the place of each entity below its parent. A step of a drag is one
  `ChangeCommand::transforms` for all, always of the same field, or the history would end the edit.
- **A box selects what is in it as a whole** (`viewport::in_box`): one that only had to touch would
  always take the floor. An instance of a prefab counts as one thing.
- **Folders, the eye and the lock are lists of ids** (`scene/editor_data.rs`), in the field `editor` at the
  end of the file, and `Roots` has them while the scene is open. They are edits as all others: undone,
  and unsaved until a save. What is gone from the scene is left out by a save, but not while a prefab is missing. A package
  has no such field.
- **`EditorHidden` and `EditorLocked` follow from those lists.** `SceneDocument::apply_flags` gives them to the entities after
  each command and in `sync`. Never insert one yourself: use an `OutlinerCommand`.
  Ask `is_marked`, which also looks at what an entity is below.
- **Play clears what is hidden** (`PlayModeSnapshot::take`), as the package shows it, and Stop brings it back.
- **A folder is for roots only.** `Place::folder` says which, so every move, copy and undo carries it.
- **During a gizmo drag no shortcut acts.** Half a drag is no state of the scene: a save or an undo
  there would give the number of a saved state to something else. Play, a save from elsewhere and
  another tab end the drag first (`App::finish_gizmo_drag`). It also ends when its handles or the
  selection go away, always as a step for the entity that was dragged.
- **A file that cannot be read has no document.** `open` of an editor returns the error and does not
  fall back to an empty one: Ctrl+S would put that in place of what can still be repaired by hand.
  Nor does Ctrl+S write a mesh without edits, so whatever draws one must set `dirty` for every edit.
- **What a key does is written in `content/input/default.input`**: actions, and mapping
  contexts that bind them. Project Settings ▸ Input edits it, and a save there or by another program is used
  in every open scene at once. The code has no defaults: without the file a game has no keys and says so (in
  the editor the page is empty), and a package is not made. While the file has a mistake, the page shows it in place of the rows, the Console
  has it with its line, and a save is refused; so it is while the page has edits and another program changed
  the file, until you choose. Multiplayer uses the same actions, which `read_input` updates before it
  and before the schedule. The game turns the contexts `global` and `gameplay` on by name, and graphs find an
  action by its name, so a rename in the page does not reach them.
- **A rename of an input is saved with the scenes that have it.** The closed ones are written together with the
  input file, all or none, each with a line in the Console; the open ones get an undo step, after Stop if the game runs.
  The file keeps the old names (`renamed`). A scene that still has one, since it was left out, closed without
  saving or comes from another branch, is offered on the page with Update. So nothing keeps a list of what is to do:
  `input_page/scene.rs` reads what the scenes say, overrides of instances too. Prefabs are only listed.
- **Scene shortcuts are `Keymap` actions**, handled in `App::handle_shortcuts` after the panels
  are laid out, so it knows whether a field has the keys and does not ask `global_keys_free`,
  which runs before. Another document must not hand Undo or Delete on to the scene. The asset
  browser has a Delete of its own, but leaves Undo and Redo to the scene. On a keyboard with other letters, such as Cyrillic, a shortcut
  goes by the physical key.

### Viewport Input Priority

1. Gizmo interaction (highest)
2. Camera controls
3. Entity selection
4. Panel interaction (lowest when cursor in viewport)

What floats on the picture (tools, View menu, compass) lies inside the image rect, so the camera,
picking and the gizmo see the pointer there too. `Overlay::covers` in `viewport_crusty.rs` tells
them it is not on the scene: a new thing on the picture goes into `Overlay`, not only into the
drawing.

### Input while ejected

Ejected (F8), the game runs on an empty `InputManager` and without a `GamepadState`, while the
editor reads the real one to fly. `App::update` runs `start_frame` and the schedule inside
`input::with_input_hidden`: a new call there that reads keys goes inside it too. Multiplayer needs none: it goes by
the actions that `read_input` made. On the way
back, `App::toggle_eject` calls `InputManager::release_all`, so that a key still held is not a
press for the game.

### Closing and unsaved work

- **Every close goes through `game_client/src/app/unsaved.rs`:** the window's ×, File ▸ Exit,
  Quit in the palette, scene tabs, document tabs and float windows. It asks Save / Discard /
  Cancel when something would be lost, and a save that fails keeps the thing open. Do not call
  `process::exit` or drop an editor's state anywhere else.
- **A new kind of document editor**: the compiler asks for its name
  (`SecondaryWindowKind::document_name`) and its tab (`EditorTab::to_window_kind`,
  `from_window_kind`). It does not ask for the rest: add its state to `documents_to_save` and
  `close_document` there, and its save to `save_secondary_editor` in `app.rs`. That gives it the
  dot on its tab, the question on close and its line in the exit dialog.
- **It also needs a copy in `app/autosave.rs`:** `text_to_copy` gives what a save would write, without
  changing the document, and `restore` opens it from another place and calls its `mark_unsaved`, so
  that no undo makes it look saved. `CopyOf::at` in `editor/autosave.rs` knows it by its extension.
  `work_of_each_kind_comes_back_after_a_crash` goes through all kinds.
- **A copy goes as soon as its original is saved or closed**, and all of them when the editor closes
  itself (`prepare_exit`). What ends it in another way leaves them for the next start.
- **Save All is a close of nothing** (`CloseTarget::Nothing`): the same list and the same save as
  the exit. The status bar's "N unsaved" shows that list.
- **Slow work goes to `game_client/src/app/background.rs`:** one job at a time runs on a thread
  (cooking collision, importing models), the main thread takes over what it made, and the status
  bar shows it. An exit waits for all jobs, and Play for the cooks. A job waits while a build
  copies the project's files, but for a cook, which writes none that the build copies. A build does
  not copy them while a job runs. A cook that is
  still held when the game starts runs after it stops. A headless run waits for a job in the
  frame after it starts, so that it stays the same twice.
- **A save writes with `utils::atomic_file::atomic_write`**, so that a write that fails halfway
  keeps the old file.
- **Files that belong together are saved with `utils::save_together::save_together`,** as the sectors of a world and its scene. It writes them to
  `.saving/content/` beside `content` first, then a list of them, and only then puts each into its place. A crash leaves all of the old ones or the list,
  and whoever reads such files next ends the save: call `asset_source::finish_saves` before, and keep what it gives while you read.
- **A save function returns its error** and the caller reports it. One that only logs lets
  "Save" close a document that was never written.
- **An Inspector row edits only when the user does.** A row that normalizes, clamps or
  fills in a default while it is drawn marks the scene unsaved as soon as its entity is selected.
  `a_look_at_an_object_is_no_edit` draws every component with odd values.
- **Stop calls `interrupt_edit` before it brings the scene back,** or a number that is half typed would go into the scene
  after it: the objects have the same ids.
- **What the game made without an id cannot be edited,** as no command can name it, and its widgets are texts: a script reads them with
  `AssertWidget(…, text: …)` and not `value`. So is runtime state, which is under `Live`:
  `dock/inspector/Live/Character Movement/Speed`.
  What a graph spawns from a prefab has one.
- **The game has no keys while a text field of the editor has them,** nor one that is still held after that.
  Whatever gives it the mouse ends that (`give_mouse_to_game`).

### Layout profiles (per-document layouts)

The dock has one tree per *document kind* (`dock_crusty::LayoutProfile`: `Scene`, `AnimGraph`,
`ScriptGraph`, `BlendSpace`, `Curve`, `Mesh`, `Table`); the focused document picks which one is live.
Gotchas:

- **The `documents` marker is never rendered.** A stored (inactive) profile tree holds the tab id
  `documents` where its document strip goes; `swap_profile` splices the real document tabs in
  there. Every default tree has exactly one marker (test-pinned); a stored tree that lost its
  marker falls back to `default_tree`. A marker that leaks into the live tree is stripped on load.
- **Gather rule.** Document tabs (`viewport:*`, `graph:*`, `curve:*`, `blendspace:*`, `mesh:*`, `table:*`,
  `ia:*`, `mc:*` — `is_document`) live in one leaf. Docking one beside another works until the next
  swap, which gathers every document back into the incoming profile's strip (strip order, then
  strays in traversal order). Side panels stay in whichever profile tree they were docked in.
- **Documents and side panels never share a leaf.** `can_join` keeps a carried tab off the tab bars
  and the `center` target of the other kind; it can still be docked beside them. `settle`, called
  each frame before the dock is laid out and on load, takes apart a leaf from an older file.
- **Full size hides the other panels, it does not close them.** `DockState::maximized` leaves the
  tree as it is and draws one leaf over all of it, so "is it in the tree" is not "is it on screen":
  ask `is_tab_showing`. Opening a panel that is hidden brings the layout back. It is not saved.
- **`focused_document` is not the dock focus.** `DockState::focused_tab` is whatever was clicked
  last, side panels included. `App::focused_document` remembers the last focused *document* and
  only changes when another document takes focus or the current one closes. Profile swaps and the
  graph side panels (`focused_graph_key`) follow `focused_document`, so clicking Assets or Console
  never swaps the layout or blanks Details/Variables/Preview.
- **`dock_crusty::key_owner` is the one rule for who gets the keys**: the scene, the asset browser
  or a document, by the panel clicked last. Edit actions (`edit_target_document` →
  `active_graph_key`) and the frame shortcuts ask it too. While the asset browser has the keys, the
  scene's Cut, Copy, Paste, Duplicate and Delete do nothing; Undo and Redo still work. A new panel
  that reads keys takes a `has_keys` from it. A float window holds one panel, which always has them.
- **Layout file v1 → v2.** `editor_layout_crusty.ron` gained `version`, `active` and `profiles`
  (inactive profiles only — `profiles` never contains `active`). `tree`/`state` stay the active
  profile's live copy. A v1 file (no `version`) loads as the `Scene` profile as it is and is
  rewritten as v2 on the next save. View ▸ Reset Layout resets the active profile only; Reset All
  Layouts resets every profile. A *stored* profile never re-reads `default_tree`; a profile with no
  stored tree yet does on its first activation (every non-Scene profile after a v1 migration, all
  of them after Reset All, one whose stored tree lost its marker).
- **A layout is chosen for a kind of document.** `chosen` has the `LayoutName` of a profile, and none
  means its default (`ReadyLayout::of`). `choose_layout` puts the live tree in `shelved` under the
  layout it leaves, so each layout is found as it was left; Reset Layout goes back to how it came or
  was saved (`own`). Every change of the live tree, of profile or of layout, goes through
  `exchange_tree`, which moves the documents over. `chosen`, `own` and `shelved` are optional in the
  file, so it is still v2. The host passes `focused_document`, or a click in a side panel before the
  choice would bring another document to the front, and with it another scene. A panel in a float
  window is taken out of the new tree (`App::layout_changed`).
- **The bottom panel is a heuristic.** `bottom_leaf` picks the leaf with the most of
  Assets, Console and Profiler. Ctrl+Space
  (`view.toggle_bottom_panel`) folds it: `Leaf::collapsed` gives its room to its neighbour and
  keeps its tabs, order and split. `open_tab` on a folded tab unfolds it, and a tab dropped on the
  dock never lands in a folded leaf. So `is_tab_open` (docked) and `is_tab_showing` (in front, not
  folded) differ: the status bar chips and `toggle_panel` ask the second. The key acts in the main
  window only, not in a torn-off one.
- **`keymap::global_keys_free` is the one rule for a `Global` shortcut.** Ctrl+Space goes
  through it; a new global key should too. The palette hotkey does not, since the palette opens over
  a dialog (Quit over Save As). It takes plain facts (the game has
  the keys, a tab drag, shortcut capture, the palette) and the gui `Context`, so the keymap depends
  on no panel. Behind a menu, popup or dialog it is false (`Context::input_blocked_by_modal`,
  which knows all three).
- **A key that hides something calls `Context::drop_absent_focus`** at the end of that frame, or a
  field in it keeps the keyboard. A click or Enter in the palette already releases it. Do not do it
  every frame: lists skip the rows that are scrolled away, and a rename there would end.
- **`Keymap::take_press` is for a shortcut that changes what is under the pointer.** It takes the
  press out of the input, so the panel that appears does not act on it too, and ignores repeats.
  It keeps to `dispatch`'s rules (`resolve` in `Global`, `Live` only), so it takes `Global` actions
  only.
- **A panel's minimum width beats its stored split.** `dock_crusty::min_panel_width` keeps the
  Inspector and the graph Details at 280 px while their neighbours have room; the stored ratio is
  not changed, so a wider window gives the user's own split back.
- **The document strip is the leaf marked `Leaf::strip`**, and `strip_leaf` is only that. It stays in
  the tree without tabs, so a scene can be carried off and brought back to its place. The search for
  the leaf with the most documents is in `settle_strip` alone: a strip left without tabs beside a
  document, or a tree from before there was a mark, gets the mark where the documents are. So close
  a tab with `CrustyDockLayout::close_tab`, not on the tree: `app.rs` settles every frame, but
  `close_scene` reads the front document right after the close. `app.rs` does not settle while a tab
  is carried, or the place it came from would be gone. The row's height is `DockState::strip_height`:
  0 beside a document with full size, and while its tabs are hidden; then the leaf has the corner
  triangle, as any leaf.
- **Profile gate vs preview gate.** `profile_of` uses `GraphDomain::is_animation_family` (machine
  *and* embedded rule graphs get the AnimGraph layout); `anim_preview_body` needs `is_animation`
  (the machine), so a focused rule graph shows the Preview panel with "Not an animation graph".
- **One preview target at a time.** A graph's preview strip drives exactly one target: a bound
  ECS `AnimGraphRuntime` when one exists (the Anim Preview panel then *mirrors* it read-only,
  chip `LIVE · name`, no Play/Pause), otherwise the panel's own `AnimMachine`
  (`PANEL_INSTANCE_ID`). `fold_anim_panel_previews` in `app.rs` decides per frame. Panel machines
  live in `scene.anim_previews` and are pruned when nobody drew them last frame — the next draw
  restarts at ENTRY, so hiding the panel resets the preview by design. `build_anim_previews`
  records one command buffer per frame under the fixed `ANIM_PREVIEW_TAB` key and stops at the
  first entry that records; a second Anim Preview surface needs per-graph target keys first.

## Physics Patterns

### Body Types

```rust
// Dynamic: Affected by forces, collisions
RigidBodyType::Dynamic

// Kinematic: Moved by code, affects dynamic bodies
RigidBodyType::KinematicPositionBased

// Static: Never moves, infinite mass
RigidBodyType::Static
```

### Sync Timing

```rust
// `PhysicsStepSystem` runs in PreUpdate, after the animation systems, and
// marks what moved, so that transform propagation (PostUpdate) picks it up.
for entity in physics.step(delta, world) {
    commands.mark_transform_dirty(entity);
}
```

## Collision Pipeline (M2, cooked chunks)

Summary in `docs/roadmap/COMPLETED.md` ▸ Task M2; the full plan is in git
history (see the note at the top of that file).

### Conventions

- **Queries run in Z-up world space** — `game_shared::collision::ChunkStore`
  is the one query layer for client and (M5+) server WASM. Never query Rapier
  for static world geometry.
- **World grid**: `game_shared::world_grid`, `CHUNK_SIZE = 64.0`, `IVec2`
  chunk coords. Shared with M8 interest cells.
- **`StaticCollision` is opt-in** — unmarked meshes don't cook. Falling
  through the floor usually means the mesh isn't marked.
- Border triangles are **duplicated** into both chunks with the same stable
  triangle id; queries dedup by id (earliest TOI, tie-break lowest id).

### Cooking workflow

```bash
cargo xtask cook [scenes/<name>.scene…]   # without a name: every scene
```

- Nobody has to run it for a game: the editor and the game that runs from the project cook a scene when
  they open it, the editor also when it is saved, and `cargo xtask package` cooks the scenes that it packs.
- It is a rule of `crates/cook` (`collision`), so it runs only if the scene, its world manifest, the heights of a sector or an imported
  mesh with collision, or a list of props that collide is another. It then writes only the cells that came out as others. The results are in `.cache/cook/`, outside Git; the engine reads them through
  `asset_source` as `collision/<scene name>/manifest.ron` + `<x>_<y>.ccol`. The scene name is the path below
  `scenes/`, so `scenes/sub/demo.scene` has `collision/sub/demo`. A scene elsewhere has no collision.
- **Only the servers' world (`greybox`) has its collision in Git,** in `content/collision/greybox`: servers are filled
  from it and tests read it. Opening the scene does not write there; saving it, Build Collision and `cargo xtask cook` do.
  A server has its own copy in a table: run `cargo xtask host` again after that.
- **Client and server compare one number,** `collision_hash` (`game_shared::collision::format`), made from the places
  and the hashes of the cells. A client without the collision of the server's world does not join.
  A server filled before M16.3 has a number made in another way: fill it again (`cargo xtask host`, `fill-world`).
- **`FLAG_BLOCKING` is ground on which nobody can stand,** also on a flat floor. A test world
  with it shows no error: its players hover there and fall for ever.
- Bump the version of the rule (`crates/cook/src/collision/mod.rs`) whenever its output changes for identical
  input. `crates/cook/tests/collision.rs` has the hash of each scene, the same for Linux and Windows. So nothing in
  a rule uses the system's `sin` or `cos`: `libm` has them.

### What a package has

```bash
cargo xtask cook --explain [scenes/<name>.scene…]   # what is in the pak and why, and what is not
```

- **A file that only code names is missing in the package** until it is in `always_packed` of `project.ron`; so is one
  whose path a graph puts together. An entry that ends in `/` is a folder. The game then says which file it does not find.
- Everything else is found by itself: any text in a scene, prefab, material, graph, blend space, `.import` file or
  Claw script that is the path of a content file counts, from `content/` down or beside the file.
- Further scenes: `cargo xtask package <first> <others…>`. A graph that opens a scene by its path brings it by itself.
  The servers' world is one that only code names, so it is in the list too, and `--connect` needs it.

### Heights in the collision (M16.7)

- **The ground of a cell may be a grid of 33 × 33 heights** (`game_shared::collision::heights`), and its triangles
  are made when a cast needs them. The diagonal of a square, from (x + 1, y) to (x, y + 1), and the order of the corners
  are part of the result: with others a cast ends in other bits, and client and server have to agree.
- **A triangle on the border of two cells belongs to one of them,** and only the heights of the edge are in both.
  So a query asks every cell that it touches, also when it ends exactly on the border.
- **`.ccol` is version 2 only with heights.** A new section that a reader must not skip needs a new version, too.

### Terrain (M16.8)

- **The ground of a streamed world is a file for each sector of 4 × 4 cells,** `game_shared::terrain::Sector`: 129 × 129 heights in
  `f32`, 2 m apart, and the path of one material. The world manifest lists them. Paths there count for a package, and so
  does the material in a sector. The files are binary in the project, too: like a picture, nobody edits them as text.
- **Nothing else has the ground.** The cook copies the heights of a cell into its collision, and the client makes the mesh from them on
  a worker thread when the cell loads (`engine/world/ground.rs`). A test compares the two triangle by triangle.
- **Two sectors both have the heights of the edge between them,** and the cook refuses a world where they differ. Who changes such a
  height writes two files, or four at a corner.
- **A changed height changes the collision of the cells that have it:** one, two on an edge, four at a corner. The *shade* reads one height
  further, so the picture of the next cell can change where its collision does not.
- **The two highest bits of a triangle's id say what it is of:** 0 the ground, 1 a prop, 2 an entity. The lowest id wins a tie, so the ground does.
- `greybox_gen` writes the heights of the servers' world. Cook its collision after that: `cargo xtask cook scenes/greybox.scene`.
- **A file `sculpted` beside the heights says that somebody changed them by hand.** Then `greybox_gen` and `cargo xtask big-world` write over them
  with `--force` alone, and `greybox_gen --check` leaves them out. It belongs into Git with the heights.
- **In the editor the heights of now are those of the document,** `Roots::ground`, and not those of the files. Who loads or replaces a world there calls
  `App::load_streamed_world`, or `ground_was_read` after it, or work that is not saved is gone from the picture.
- **The step of a stroke has the heights themselves, before and after it.** Its undo leaves out the places that have neither, because somebody else has changed them since.
- **The mouse is on the ground of before the stroke** (`GroundEdits::under_the_mouse`), or a hill that grows under the pointer would pull the brush towards the camera.
- **A place on an edge has the same weights in all its sectors,** as with heights, at each level. `Paint::set` leaves a place alone if one of them is not read: it would make a line.
- **The weights of a place add up to 255.** A file where they do not is refused. The brush keeps finer ones while a stroke goes on, or a weak one would do nothing.
- **Painted files belong to one scene:** `paint/<scene>/`. Another scene on the same heights has its own list, or none.
- **To paint a world, all its sectors need one material,** which becomes the first of the list. The Inspector says so where they do not.
- **A client or a listen server does not start while the ground is unsaved:** the server has that of the files, and players would hang above it.

### Collision of props (M16.12)

- **A kind of prop collides only with a mesh of its own for that,** `collision` in the world manifest's `prop_kinds`; what is drawn never counts. Keep it to
  some 20 triangles: every prop of the kind has its own copy in the collision of its cell, and in each cell that it reaches into.
- **A triangle's id is made of the path of the list, the prop's place in it and the triangle's number.** So another order in a list is another collision.
- **The parity trace `props` runs in a cell of its own,** `game_shared/src/motion/traces/props.ccol`, and not in the servers' world. After a change of the format:
  `cargo test -p cook write_the_cell -- --ignored`, then `cargo test -p game_shared record_props -- --ignored`.

### Levels of a mesh (M16.11)

- **An error is a distance that was measured,** the largest between the two surfaces, and not an average. With summed quadrics it was twice as large for the same number of triangles.
  The open edges are measured on their own: a narrow notch that closes is nowhere far from the surface.
- **A shadow may not be finer than what throws it.** The camera's level lies up to a pixel inside of the whole mesh, so a cascade that drew the whole one shadowed it: a dark dent on a
  ball. So `CullView::level` gives a cascade the camera's error at least, up to the cascade's far corner.
- **A level of at most 16 triangles keeps no seams of the texture, only its open edges.** There is no room for them, so it is only for what is about 8 pixels wide.
- **A shadow can change when the camera turns:** the pixel at a caster's depth decides too, up to the cascade's corner. In the first cascade, at 1080 lines, that is 3.7 cm where a texel is 2.
- **Who changes a level, `Detail` or the simplifier** runs the scenarios that end in `_whole`, which `--level 0` draws, and the count
  (`cd tools/big_world && cargo test the_path_over -- --nocapture`). A finer shadow costs much: two thirds of a texel come to 1.76 million triangles instead of 1.14.
- **The same mesh gets the same levels on every system.** They are in the hash of the big world and of the import tests, so the simplifier uses no function that rounds differently.
- **A corner is a place, and vertices that look alike are one:** an FBX file gives each triangle three of its own. Another normal or place in the texture makes a seam, another tangent does not.
- **A crowd gets thinner far away,** for what is under two pixels is not drawn: `bench_100k` shows 24,900 of its 42,500 boxes. One pixel would be 2.1 million triangles over the big world.

### Streamed props (M16.12)

- **A click in the editor goes through a prop** and selects what is behind it, for it is no entity.
- **A mesh of a kind that changes on the disk shows once the scene is loaded again,** and so does a list of small ones with the same numbers of each kind.
  A `.mesh` file that an entity or a preview of the editor has too shows once the editor starts again, as it does for them.
- **Ask `MeshManager::is_pinned` before drawing a mesh for longer than the world is there,** and load it if it is not: one that only a prop has goes with the world, and another takes its slot.
- **Props that are missing never hold back the ground.** Without a mesh of one kind the world has none at all, and a warning says which; without its list a sector has no small ones.
- **The pictures of the ground are taken with `--no-props`.** Dense rocks differ more from their whole meshes than the level tolerance allows: 0.9 to 2.4% of the pixels of the
  small big world, for a level may be a pixel off and each rock has an edge. Half a pixel comes to 0.4 to 1.5% and nearly twice the camera's triangles.
- **That the small ones end with their sector cannot be seen:** `big_world_props_near_whole` and `…_above_whole` draw them everywhere.

### Sectors and levels of the ground (M16.10)

- **A level is chosen by its error in metres,** the largest difference in height to the 2 m heights, and a view says how much it allows. Half a pixel for the ground,
  not one: with one, `big_world_whole` was over the level tolerance.
- **The error says nothing of the light.** Bumps of 5 cm over 4 m are smaller than a pixel far away and still change the shade by about 20 of 255.
- **Every edge has a skirt,** as deep as the worst levels on both sides together. It leans outwards a little: seen from right above, one that hangs straight down has no
  width, and the background shows through.
- **`--whole-ground` draws all cells with every height and no skirt.** The scenarios of the big and the rough world are compared with it and `--level 0`.
  Who changes a level, a skirt or a distance runs them.
- **Only `sectors.rs` decides what is visible.** It despawns the sector's entity and spawns those of its cells in one update. Nothing else may spawn or hide ground.
- **Do not count the entities with `StreamedGround` to see whether a cell is loaded:** a loaded cell has none until its sector switches.
- **What does not wait for a cell sees the sector.** A click, a test or a picture near the camera may need `is_loading()` to be false first.

### The big world (M16.9)

- **Fly before a merge that touches streaming, the cull, the cook or the geometry store:** `cargo xtask fly --headless`, about 9 minutes on the
  agent machine while others build there. `cargo xtask verify` has three frames of the small world only. `docs/FLAGS.md` has the commands.
- **A flight without a window cannot show a cell that comes late,** for it waits for each. With `--slow <frames>` all of it comes so much later: then no sector may have a hole, some have to wait for their cells, and those around the camera must still be there in time. `cargo xtask fly` can, and counts on a real GPU and a
  release build. On a software renderer it shows only that the run works.
- **A cell is missing as soon as the camera is in the next one,** because the 25 cells are those around the camera of that frame. So whoever loads only
  those is always late: both flights load one ring more of the collision (`fly::streaming`).
- **A texture that cannot be read makes every cell with that material incomplete,** for good. `--late textures:…` takes the material from one cell only.
- **The camera is placed before the streaming,** and again after it. Placed once, afterwards, the cells are those of the last frame.
- **The generator uses integers for the heights** and no `sin` or `powf` of the system, so its hash is the same on Linux and Windows. RON's pretty printer writes
  CRLF on Windows unless it is told not to: `utils::project_ron::pretty()` does, for every file of a project.
- **The large props decide how many triangles there are.** Before a rule for levels or their sizes changes, run the count:
  `cargo test -p big_world the_path_over`.

### Precision: shape-casts and contacts run in f64

parry's f32 GJK terminates at ~1e-3 relative error — too coarse for the
1 mm / 0.1° battery tolerances and for stable face-vs-edge contact ordering
at triangle seams. Per-triangle shape-casts therefore widen to `parry3d-f64`
(same `=0.20.2` pin). f64 add/mul/sqrt is IEEE-deterministic on both x86-64
and wasm32, so client/server parity holds. Cooked chunks stay
f32. Rays run in f64 since M16.7: rounded into each cell's own coordinates, one could pass between two cells. Never "simplify" the cast path back to f32.

Contacts widen for the same reason: in f32 a gap of 1 mm can read as 7 mm. A
capsule's contact is measured from its core segment, less the radius, because
the normal of an overlap is unreliable where triangles meet.

### Character motion: keep a gap (`motion::step`)

**A cast that starts in touch with a surface is blocked at once, in every
direction**, also away from it. So a character must keep a gap: `motion::step`
restores 1 mm (`MIN_GAP`) at its start. Without it, half of all players were
stuck for good after half an hour of walking on slopes.

While a character is sunk deeper than one step can push (`2 * skin`, 4 cm),
`step` only pushes it out: no input, no gravity, velocity zero. A cast from
inside a surface can hit from any side.

### Golden battery

- Cases: `game_shared/tests/data/collision/battery.ron`, run against
  checked-in canonical `.ccol` chunks in the same directory. M6 reruns the
  identical files in server WASM.
- After changing the test geometry or format:
  `cargo test -p game_shared --test golden_battery regenerate -- --ignored`
  (a drift-guard test fails until you do).
- `game_shared` must keep compiling for `wasm32-unknown-unknown`
  (`cargo check -p game_shared --target wasm32-unknown-unknown`).

## Serialization Patterns

### A Component Is Described, Not Serialized

```rust
/// Lifts whoever stands on it.
#[derive(Debug, Clone, Default, Schema)]
pub struct Lift {
    /// How fast it goes.
    #[schema(unit = "m/s", range(0.0..=20.0))]
    pub speed: f32,
    /// The door that it opens at the top.
    #[schema(entity = "Door")]
    pub door: Option<Uuid>,
    #[schema(transient)]
    pub height: f32,
}
```

Files, copies, undo of a delete, Play and prefabs follow from this and from one line in the
registry. A component has no serde, and no list of components has to be extended. Recipe: the
`add-component` skill. Everything else that is saved (settings, graphs, materials) uses serde.

### Entity References in Saved Data

Save the `EntityGuid` of the entity, never a `hecs::Entity` and never a name.

- `scene/read.rs` reads every scene, for the editor, the game and the tools, and spawns nothing: a
  scene that is refused (a newer version, a circle of parents) leaves the open one alone.
- **An entity without an id gets one from the scene's path** (relative to `content/`, with `/`)
  **and its place in the file**, so every program finds the same one. Moving entities in such a
  file by hand changes their ids; saving it once in the editor writes them down.
- Of two entities with one id the first keeps it.
- **An id that nobody has leads nowhere**, and is written back as it was (`MissingParent`).
  A parent that a file names without an id gets the nil id then, so that no entity of that name takes the child later. The nil id is nobody's:
  an entity that has it in a file gets another. A name
  finds a parent only in an old file that has no id for it, and only if one entity has that name.
- The version of a scene and a prefab is a whole number and is read before the rest. A change that
  an older build must not read raises it.
- **A file with a link to a prefab, or with a `parent_instance`, has version 2.** A scene without one is still written as
  version 1; a prefab always as 2.
- **An instance whose prefab cannot be read stands alone** in its place, with a message, and the scene loads. A
  package is not made of such a scene. A circle of prefabs refuses the scene and names its files.
- **A tool reads a scene with `read_scene_with` and its own reader of files,** never with `read_scene`, which takes the
  prefabs from the files of the game. So the collision cook has them among its inputs.
- **To name an entity inside an instance** (as a parent, or in a graph value), take its id as it is in the open scene.
  Inside a prefab file take the id that the prefab's own resolved tree has.
- **What is added below a part of an instance names the instance too** (`parent_instance`). When the part is gone, the entity
  stands below the instance, keeps its old parent in the file, and is back in its place when the part is. Inside a prefab
  the scene does not know that: it has a message, and the entity stands below the instance there.
- **In a prefab file each entity after the first needs an id of its own.** One without would get it from its place in the
  list, and the overrides in the scenes would go to another part after the next edit.
- **An override on an entry of a graph's values names its kind:** `Key("speed"), Case("Float")`.
- **To write entities of the editor's world as data, go through `serialize_subtree` or `serialize_scene_to_string`,** never
  part by part with `EntityData::of`: only they know which entities are parts of an instance and write its link instead.
- **To put such data into the editor's world, use `SceneDocument::resolve` and `spawn`.** Without the `Instance` that
  they give the root, the next save would write the parts as plain entities.
- **A command that changes a part needs nothing special** if it is made of `ChangeCommand`, `DeleteCommand`, `SpawnCommand` and
  `MoveCommand`. Moving a part is refused, with Unlink as the way out.
- **What is in the world and in no scene has the marker `NotInScene`** (`ecs/hierarchy.rs`): the streamed ground, and the light around a prefab. Lists of a scene's entities ask `.without::<&NotInScene>()`.
- **Keep no `Entity` of an instance across a frame.** A changed prefab file, and undo of a deleted part, build it again. The ids stay.
- An empty `material_paths` means the model's own materials. Draw with `MeshRenderer::materials()`
  and never copy the model's into the list: a model that later gets another slot would not show it.
  When its `.import` file is written, the watcher sends `ImportFileChanged`, and all open scenes read it again.

## Component Schema Gotchas (M18.2)

- **Reading a file corrects nothing.** `capacity: 4294967295` or a light with `NaN` is in the
  component as the file has it. A limit goes where the value is used: the particle capacity is
  clamped in `render_loop.rs`, where the packet for the renderer is made.
- **What this build does not know is kept, not refused:** an unknown component, field, choice, list
  item, or a number that does not fit. It is in `KeptData` on the entity, and the component has a
  stand-in. `ComponentRegistry::read` gives both together; never save or copy the Rust component alone.
- **Change a component of the scene through its value** (`ComponentType::read`, then `insert`), as a
  `ChangeCommand` does. Rust does not see what nobody knows, such as an item between two others of a list.
- **A field outside the components that nobody knows is kept too:** of an entity or its `Parent` entry in `KeptData` (`UnknownFields`), of a change of
  an instance in its `Override`, and of the whole file or its `editor` part in `EditorData`. What reads a new part of these
  files calls `read_unknown`, and what writes it `write_unknown`. Refused is what a save could not write back: a field whose key
  is no name, and in an instance what only an object has, `components` or a `type` in the parent. A damaged value of a known part, such as text where
  `editor` has a list, is left out, and the load says so.
- **What a file means that leaves a field out is not always the default of a new component:** a
  body without `linear_damping` has 0, a new one 0.05. That is `missing`.
- **`Data` has to be in scope** for `to_value` and `from_value`; `EntityData::with` and `get` need
  only the type.
- **`tests/data/component_files.txt` was written by the code before M18.2** and is never written
  again. Differences since are in `component_files_changes.txt`: `WRITE_COMPONENT_FILES=1` writes
  that one, and its diff is what a reviewer reads.

## Table Gotchas (M18.6)

- **A new table:** a struct with `#[derive(Schema)]` and flat fields in `game_shared`, `impl TableRow` with its path, one line in
  `table::types()`, and the file. Nothing else has to know it: the cook packs it and the client reads it.
- **A field without a value is a mistake,** unlike in a scene. A new field needs `#[schema(missing = …)]`, or the files have to get it.
- **A row is known by its key,** also in the database later. A new key is a new row, and the old one is gone.
- **`range` is a check here** and not only a limit of the editor. Give a number an upper end too, if the server loops or adds with it:
  a radius of 1000 km is a finite number, and Nova would look at a billion cells.
- **The hash is pinned** in `game_shared/tests/tables.rs`. If the number of the sample changes without its text, clients and servers of two
  builds refuse each other over the same rows. That of `abilities.table` changes with each new number in it.

- **In the grid only the cells in sight are built.** What belongs to a cell for longer, such as the text that somebody types, is in
  `TableEditorState`. A cell that is scrolled or filtered away closes and gives its text to its row.
- **The details are drawn before a click in the grid counts.** A number field there takes its text when it loses the keys, in the frame of
  the click, and that number belongs to the row that was marked until then.
- **For shortcuts before all widgets are drawn use `text_has_keys()`.** It covers this frame and the previous one. `text_focused` is false until the field that has the keys is drawn, and
  the grid would take the Enter that ends a text. A dialog is a reason to leave the keys alone too: `input_blocked_by_modal`, since
  `modal_any_open` knows only menus and lists.
- **The rows keep their order while the pointer is down** (`hold_order`). The press ends an edit, by which a sorted row can move, and the
  click would end on another one.

## Node Graph Patterns (Task 40)

- **Stable slugs everywhere**: a node type's `id` and its pin `slug`s are
  serialized identity — never rename them without registering a migration
  step (`registry.register_migration(type_id, from_version, |ctx| ...)` and
  bumping `NodeDescriptor::version`). Display `name`/`label` change freely.
- **Pin renames are migrations**: use `MigrationCtx::rename_pin` — it moves
  the stored constant *and* rewrites incident edges. A props-only edit will
  silently orphan edges.
- **Consumers must not evaluate graphs by mutating `&mut World` directly**:
  when Tasks 41/45 build evaluators, node execution goes through
  `CommandBuffer` and the executing system declares access via
  `SystemDescriptor`, per the Task 32 contract (the Task 40 close-out
  records this as a standing constraint — no executor exists in Task 40).
- **Adding a node type**: prefer `#[derive(ScriptNode)]` (or a domain derive)
  over hand-writing `NodeDescriptor`; add `auto_register` only if the node
  should always exist — plugin-owned nodes register manually in
  `Plugin::build`.
- **Graph fixtures**: golden files live in `node_graph/fixtures/`;
  `UPDATE_GRAPH_FIXTURES=1 cargo test -p rust_engine write_fixture` (and the
  migration golden) regenerate them. Never hand-edit the `_expected` files.
- **Editor keys are content-relative forward-slash paths** — same key shape
  for tabs (`graph:{key}`), the resolver, and hot-reload matching.

## Graph Execution Gotchas (Task 45-A)

- **A graph names no object of a scene; the object that runs it does.** The
  variable is marked `per_object` in the graph, and `GraphRunner::values` in the
  scene has the value, by the variable's slug: a constant, or another object by
  its `EntityGuid`. The runner gives an object to the interpreter as a spawn
  alias, so one that is missing is absent and not Self, and the console names it.
  Pasted objects keep pointing at each other: `copy_of` gives them the new ids.
- **Timeline is a per-node ticker, not a wait**: `update` fires *once per
  tick* while a run is under way — the Play tick samples `t = 0` in the
  caller's activation, every later tick is an interpreter-spawned drive
  activation independent of all exec flow (`GraphInstance::tickers`, Task 41
  ticket 10). Play is therefore fire-and-forget, and a `Delay` — in the
  Update chain or after Play — parks only its own activation, never the run.
  A run of duration `d` lands its last sample on the tick that crosses `d` —
  do not assert "N ticks = N×dt seconds of curve" without accounting for the
  `t = 0` sample. `finished` fires exactly once, one tick after the clamped
  end sample, and never for a looping Timeline.
- **A pause holds the whole instance, and only the bound one** (GS-4). When
  any activation parks on a breakpoint, no other activation of that instance
  advances, no due latent wakes, no queued event drains and instance time does
  not move — one graph is one timeline of effects, and a half-frozen one is a
  state no unpaused run could reach. Conversely the `BreakSet` lives on
  `GraphRuntime`, not on the shared `Plan`: only the instance a graph tab is
  bound to ever pauses, so debugging one Duck does not stop the other three.
  `Paused` is its own `ThreadState` (no due time, resumes only on command) and
  parks *before* the node pulls its inputs, so the effect you stopped at has
  provably not happened. Step is one firing for the whole instance; Stop ends
  the session with no `halted` error, and the runtime component is rebuilt on
  the next play, so everything re-arms by itself.
- **The debugger's keys are F11 / F10, not the mockup's F5 / F10.** `App`
  handles F5 (Play/Stop) and F6 (Pause/Resume play) as raw winit key events,
  before any keymap context is consulted and without looking at modifiers —
  so `Keymap::conflicts()` cannot see them and no `GraphTab` binding on F5 (or
  Shift+F5, or Ctrl+F5) would survive. Resume ships on F11; the banner labels
  its buttons from `Keymap::chord_label`, so a rebind re-labels them. F8 (Eject)
  is taken the same way, but only while the game runs: Next Error keeps it in
  edit mode.
- **A suspension captures the whole continuation**, loop frames included.
  That is why `Delay` inside `ForLoop` works, and also why an activation holds
  **at most one** suspension — a second latent on the same activation is a
  contract violation, not a queue. Concurrent *activations* of one latent node
  wait independently (node state is shared, frames are not).
- **Exec inputs fan in; data inputs do not.** Many exec wires may converge on
  one exec input — that is how a Branch's two sides rejoin a shared tail, and
  it is unauthorable otherwise. Two *values* arriving at one data input has no
  meaning and is `InputMultiplyConnected`. Both rules live in `validate_doc`
  (`d.pin_type(..) == Exec` is the gate); do not re-derive them at a call site.
  The mirror rule: an exec **output** takes at most one wire
  (`ExecOutputFanOut`), because `PlanNode::exec` holds one target per output
  pin — a second wire would not fan out, it would silently replace the first.
  If you need two continuations, that is what `Sequence` is for. The editor
  enforces it as a gesture: dragging a second wire off an occupied exec output
  *replaces* the existing one, the same way a data input's second wire does.
- **Config rows sit under the pins**: a node's per-instance configuration
  (a Timeline's curve, an IK chain's bones) comes after its pin rows, so pin
  row `i` is body row `i` and config row `i` is body row `rows + i`. The first
  pins of all nodes are at one height and a chain in one line has straight
  wires. Everything measured off a node goes through `band_y`/`node_h`.
  Zoomed out (L2, from 35 % to below 80 %) the band is not drawn and the node ends above it.
  From there down a node is a block of its color with its name in 11 px
  (`far_names`), which does not shrink with the zoom.
- **A list to pick from needs the host**: `GraphLists` (`graph_pickers.rs`)
  puts the project's files, the editor's icons and the bones of the graph's
  skeleton on every open graph once a frame. A new text property that names a
  file or a bone gets one arm in `Pick::of`; without a list to show (no such
  file, no skeleton) the field is a plain text field. A mesh or a clip is read
  once, as the Preview and the scene do; one that was missing is tried again
  when the asset registry changes.
- **What a compiler takes for a missing property is what the editor shows**:
  taking a value back removes the property. A rule read a missing number as 0
  where the node shows 1; the test over all rule nodes keeps the two together.
- **A canvas text measured outside `Ui::heavier_text` is too narrow**: nodes and
  Details are drawn in the medium weight. Measure with the same setting, or the
  text runs over its box.
- **Cubic curve tangents are time-scaled Catmull-Rom, deliberately**:
  keyframes are not uniformly spaced in time, and the uniform form overshoots
  badly when they are not. The finite-difference form scaled by each segment's
  duration is C1, degenerates to a straight line on collinear keys, and is
  what an editor's "auto" tangent gives — so the plot draws what the
  interpreter samples. Never reimplement sampling; call
  `curve_asset::Track::sample`.
- **Every author-side write invalidates the whole plan cache.** Saving a
  `.graph`, a `.subgraph` or a `.curve` calls `GraphPlanCache::invalidate`,
  which is `invalidate_all` — a subgraph inlines into its hosts and a curve
  track is a Timeline pin, and the cache does not track either reference tree,
  so dropping one key restarts the hosts *onto their stale plans*, which is
  worse than not invalidating at all. The editor's own resolver needs nothing:
  it is rebuilt from open tabs + disk every frame, open tabs winning.
- **A save is what makes a plan stale, so the save path invalidates** —
  not the file watcher, whose echo guard returns early precisely because the
  write was ours. Both `save_graph_editor` and `save_curve_state` follow the
  same shape: write, then invalidate. Adding a third asset kind means adding
  the second half too.
- **A graph-spawned entity is a full citizen**: it gets an `EntityGuid`, and
  each entity of the prefab with `RigidBody` + `Collider` is registered with Rapier
  where it stands, on the spawn tick (`physics::register_entity`) and removed on despawn
  (`physics::deregister_entity`, walking the subtree *before*
  `despawn_recursive` dissolves it). Registration is skipped, not failed, when
  no `PhysicsWorld` resource exists.
- **Demo/fixture assets are generated, not hand-written**:
  `UPDATE_GRAPH_FIXTURES=1 cargo test -p rust_engine --lib write_runner_demo`
  regenerates `content/graphs/runner_demo.graph` *and*
  `content/prefabs/graph_cube.prefab`, and refuses to write either unless the
  graph compiles and runs.

## Animation at Scale Gotchas (Task 41.5)

- **Any new pose-affecting feature must join the forced-eval list — or tick
  every frame.** Under update-rate throttling only pose evaluation is gated;
  a feature that changes the pose on a frame the bucket skips will simply
  not show (plan risk §7.3). Tick-local sources (crossfade, play-once, event
  fired) live in `tick_entity`; external sources set
  `throttle.force_eval_external` from a *serial* system before
  `AnimGraphSystem` (foot-lock edges do this). Every source is pinned by a
  test in the "Update-rate throttling" section of `acceptance.rs` — add
  yours there too, or the next refactor silently drops it.
- **Never touch `Resources` or arming from the parallel section.**
  `AnimGraphSystem.evaluating` is set around the rayon region and `arm()`
  debug-asserts against it. The parallel closure gets an entity's two
  components and an immutable clip-cache borrow, nothing else — anything
  needing camera data, `TransformCache`, or structural changes goes in a
  serial pre-pass that lands results as component state (that is exactly
  what the significance pre-pass and IK target resolution do).
- **`model_space` (and everything IK) is mesh-local** — pre-inverse-bind.
  Converting a world target: `target_model = entity_world⁻¹ * target_world`
  with `entity_world = TransformCache::get_world` — which is the *previous*
  frame's transform (accepted one-frame latency, same as the render path).
  Going the other way (sockets → world): multiply by the entity's world matrix,
  as `debug_draw.rs::joint_positions` does.
- **Editing a bone's model-space matrix does not move its children.**
  Phase-1 FK ran already; descendants keep their stale model matrices until
  you call `ik::rewalk_descendants` over the edited set (recomputing them
  from the unchanged animated locals). Forgetting this is how a solved knee
  leaves the foot behind.
- **Two-bone IK reach is exact only under uniform bone scale.** The solver
  recomposes via TRS decomposition; a non-uniformly scaled mid bone
  displaces the tip from the target (no NaN, just imprecision) — the SQT
  pipeline's existing decomposability assumption (ruling R7).
- **Every visible skeleton is present in every ring region — `dirty`/
  revision gate evaluation and the memcpy, never presence** (rulings
  R2/R6). Regions rotate, so "skip the upload for clean skeletons" is
  wrong by construction; the cursor always advances and only the redundant
  bytes are skipped (prefix + revision match). Do not "optimize" a skipped
  skeleton out of `write_palette` — its base index must exist in the frame's
  region or its draws read someone else's palette.
- **`Some`/`None` palette frames must never interleave** (debug-assert in
  `prepare_frame_binds`, commit 5d8682e). The palette-less fallback
  rotates its own slot independently of the fence ring, so a `None` frame
  after palette-bearing frames could rewrite uniforms still referenced by
  an in-flight frame. Shipping hosts always send `Some`; the `None` path is
  for tests/tools that never mix.
- **Ring growth waits like any other frame** (ruling R14). P1's
  "fresh regions skip the wait" epoch shortcut was removed in P7: with two
  ring buffers (palettes + instance metadata) behind one `PaletteRingSync`
  handshake, skipping is only sound if *both* buffers were just replaced.
  The wait is free in steady state — do not reintroduce the shortcut when
  adding a third per-frame GPU-read buffer; join the existing handshake.
- **Foot IK is configured on the IK Chain node, not a component** (ruling
  R11): `foot`/`ankle_offset`/`pelvis` props on `anim_ik_chain`; the foot
  bone is the chain's tip, and the lock event names derive from the *chain
  name* (`<chain>_down`/`<chain>_up` clip events). Rename a chain and the
  clip's event markers must follow. `IkTargets` is inserted by
  `FootPlacementSystem` automatically — there is nothing to attach by hand.

## Locomotion & Foot IK Gotchas (Task 41.6)

- **Rapier's default friction combine rule is Average.** A friction-0
  capsule against a 0.8 floor still gets μ = 0.4 — enough to pin the
  trailing hemisphere on a stair edge while the snap pushes it down.
  `register_entity` gives colliders declared with friction ≤ 0 the `Min`
  rule so the zero wins; everything else stays Average. Zero friction is a
  stated intent, not a default.
- **A capsule wider than a tread is always an edge balance.** Radius 0.4
  on 0.3 m treads means the body never rests flat on one step; any snap or
  slope follow applied while standing presses it onto a tilted edge
  contact and shoves it forward every step — a residual slide that keeps
  the speed up, keeps friction off and rides the whole staircase down.
  Hence **never snap while standing**: `standing = grounded && !has_input`
  (intent, not speed) keeps `vz`, and grip friction plus the contact solver
  hold the body.
- **`set_timestep` must set `integration_parameters.dt`.** It only changed
  the accumulator interval before P6, so Rapier integrated at 1/60 whatever
  `fixed_timestep_hz` said. Per-fixed-step corrections (`snap_vz`,
  `step_lift_vz`) use `PhysicsWorld::fixed_dt()`, never render dt —
  overshoot into the ground otherwise.
- **`Transform` of a dynamic body is the interpolated presentation pose**
  (`PhysicsWorld::present`, ≤ 1 fixed step behind). Probe and measure from
  `PhysicsWorld::body_position(handle)`; a ground ray cast from the
  presentation position reports last step's ground.
- **The schedule validator needs a direct edge per conflicting pair** in a
  stage (`schedule.rs` checks pairs, not transitive reachability), edges
  to feature-gated systems must be `#[cfg]`-gated (dangling names are
  rejected globally), and **only a launch builds the runtime schedule** —
  or the `plugin.rs` test `gameplay_systems_validate_against_the_host_
  schedule`, which stubs the hosts' systems and uses their real
  descriptors; extend it rather than waiting for a launch panic.
- **Mixamo rigs face −X after import.** The controller faces +X, so the
  rig child's `Transform` carries a 180° yaw (`rotation: (0, 0, 1, 0)`); a
  character that runs backwards or sideways is a rig-yaw bug, not a
  controller bug.
- **A clip's bone indices assume the bone order of the mesh in its file.** A clip
  from another file (`cargo xtask import-anim`, "Animations only") is
  remapped by bone *name* when armed (`ClipSet::armed_for`, memoised in
  `AnimClipCache::armed`); bones the skeleton lacks are dropped with one
  `eprintln!` per clip set. Identical tables skip the remap.
- **Import scale 0.01 for Mixamo.** The scale of a file with clips alone has to be
  that of the mesh they are for (`Defeated.fbx.import`: 0.01): `--scale 0.01` or
  the dialog's Scale field. A mismatch is a rig that slides or floats, not an error.
- **`log::` is invisible in `game_client`** (no logger installed). Use
  `println!` / `eprintln!` for anything that must be seen (the dropped-bone
  report, schedule validation errors), and keep it terse.
- **A foot lock belongs to the planting state.** `FootState.lock_state`
  records `machine.current_state()` at `_down`; `place_feet` releases when
  the state changes, because a stop into Idle (or a jump) never fires the
  clip's `_up` and the held point would sit at the reach limit forever.
- **Foot placement writes terrain deltas, not points.** `IkGoal::Offset` is
  applied on the *pre-pelvis* animated tip; pinning the foot to the ray
  contact every frame erases swing clearance ("sticky feet") and drives the
  two-bone solver to full extension ("knee break"). Never write a `Point`
  for an unlocked foot; leave `pole: None` for foot chains so the knee is
  taken from the current pose.

## Animation Pipeline Gotchas (Task 41.7)

- **Regions cannot nest — scope over the flat document, never a container.**
  `regions` is one level deep (a state's blend tree, a transition's rule),
  so the pipeline is a *type partition* of the top-level `nodes` list
  (`is_pipeline_node`) shown through `CanvasScope`, not a region around the
  machine. Anything that walks `doc.nodes` on an animation document must
  go through `visible_nodes()` / `node_visible` or it will draw, hit or
  lay out the other canvas's nodes.
- **`parse_graph` stamps the version before domain upgrades run** — a "v3
  document" is never observable by version once parsed. Animation upgrade
  triggers are structural (`needs_pipeline_root`: machine nodes and no
  pipeline-*only* type; loose slots / chains are legal v3 content). Do not
  add a version-gated animation upgrade; and a document with pipeline nodes
  but no Output is an authored deletion (refusal), not a re-upgrade.
- **`anim_node_registry()` is the union of both families; the subsets are
  for palettes only.** The editor opens, validates, migrates and themes the
  flat document against the union; placing, validating or committing
  against a subset flags the other family as unknown types (R25). Use
  `anim_machine_registry()` / `anim_pipeline_registry()` for listing.
- **An empty `slot_order` / `ik_order` means two different things.** On a
  compiled root plan it means "nothing reachable — run nothing"; on an
  uncompiled plan (hand-built tests, the blend-space preview, nested plans)
  it falls back to index order (R13). `PlanPipeline::compiled` decides;
  always read orders through `slot_index` / `slot_count` / `ik_index` /
  `ik_count`, never `if order.is_empty()` — that shortcut solved
  unreachable IK chains (review F1).
- **Masks are keyed by host node id only.** Nested pipelines are never
  compiled, so `rt.masks: BTreeMap<node_id, _>` has no cross-document
  collision, and lifted slots carry no mask. Masks are symbolic in the plan
  and resolved per skeleton at arm (`arm_masks`); the preview arms against
  its *own* skeleton and never copies the entity's.
- **Masked overlays never silence base events or touch foot locks; only
  whole-body ones do** (U1). Markers carry no owning bone, so a masked Play
  Once suppresses nothing and a lock survives it; a whole-body Play Once
  suppresses base events by `1 − weight` and releases every lock on start
  (`slot.started()` read by `place_feet` next frame). A full-body action
  that must cut footsteps needs an empty `bones`.
- **A partial-channel layer leaks into the next frame's base.** Unkeyed
  channels keep their pre-sample value (the agreement every blend in
  `machine.rs` relies on): once a Layer whose clip keys rotation / scale
  has blended into a bone whose base clip keys only translation, the next
  frame's *base* pose already carries that rotation / scale. A test that
  reads a base pose must take it before the layer ever blends (P3's SQT
  test reads it off the arming tick).
- **The preview arms clips on any bone overlap, like the runtime.** The
  Mixamo X Bot clips name seven fingertip bones differently from
  `Defeated.fbx`; requiring full coverage (`bones_cover`) left them
  unarmed and the preview posed nothing. Only a zero-overlap set stays
  unarmed so "bones don't match" can still be diagnosed (`bones_overlap`,
  review F2) — a mismatch fixture must be *disjoint* (`["other"]`), not a
  subset.
- **Parity is proven by `assert_legacy_frame`, not by the v3-vs-v4 file
  halves.** The compiler upgrades a v3 document on a private `Cow` copy
  (R2), so compile(v3) ≡ compile(upgraded) by construction and comparing
  the two proves nothing. The golden tests compare every tick against the
  surviving legacy evaluator (`evaluate_pose` + `slot.apply` +
  `collect_anim_events`); keep that path alive as long as the tests cite it
  (review F3).
- **Runtime `disabled` strings carry a `"{graph}: "` prefix the anchor arms
  do not strip** (review F7). Only compile-time messages are anchored
  today; the preview's `status` carries the bare `layer #<id>: …` /
  `IK chain 'X': …` shape and anchors. Strip the prefix before feeding a
  runtime `disabled` string to `anchor_anim_refusal`.
- **`-p rust_engine` tests need `--features editor` — run them.** Two
  preview tests (`a_chosen_mesh_wins_and_a_mismatch_is_explained`,
  `the_entry_nodes_preview_mesh_wins_and_a_mismatch_is_explained`) had been
  failing on main since `149efed`: the by-name remap made
  `arm_clips_to_skeleton` overwrite a clip's bone table with the
  skeleton's, hiding the mismatch diagnosis. Nobody noticed until P1's gate
  (fixed in `f06b713`, relaxed to overlap by F2). The editor-feature suite
  is part of every package gate for a reason.

- **A world comes from `world_setup`, never from `GameWorld::new`.** A system
  skips in silence what its world lacks: until 2026-09-23 a scene opened in a
  tab had no animation caches and its characters stood in a T-pose, and until
  2026-12-29 no graph and no script ran there. `game_client/src/world_setup.rs`
  makes the world of the start, a tab, a new scene and the standalone game; a
  test compares their lists of resources (`Resources::type_names`). A new
  resource goes there or, from a plugin, through `ctx.add_resource`.
- **A changed asset is dropped from every open world.** Call
  `App::content_changed(path)` after a save and in a file watcher's handler, not
  a cache of `core.game_world`: a scene in another tab has its own caches, and
  would run the old graph when it comes back to the front.

- **Animation plays only in Play.** Both animation systems take their delta
  from `Time::playing_delta`, which is zero while the editor is in Edit mode
  (and while paused), so a character in the level holds the entry state's
  first frame — a posed preview, not a T-pose — and starts moving on F5.
  Standalone has no `EditorState` and always runs. The graph and single-clip
  systems ran unconditionally until 2026-09-23.

## CI and Toolchain Gotchas (M11.1)

- **CI shows one failing crate, not all of them.** `cargo clippy` stops
  scheduling work after the first crate fails. To see every site, run
  `cargo clippy --workspace --lib --bins --tests --keep-going -- -D warnings`
  for both feature sets before estimating a lint fix.
- **Linux cannot lint `cfg(windows)` code.** After fixing a lint, search for
  the same pattern in the Windows-gated files (`editor/desktop_sampler.rs`,
  `editor/relaunch.rs`, `utils/atomic_file.rs`). Only the Windows job proves
  them.
- **The compiler version is in `rust-toolchain.toml` and nowhere else.** CI
  runs `rustup toolchain install`, which reads it. To upgrade, change
  `channel` in a PR of its own and fix the lints the new clippy adds. Do not
  put a version in a workflow. The cargo cache key includes the file's hash,
  so an upgrade starts from a cold build.
- **Text under `content/` is LF on every platform** (`.gitattributes`). A scene
  counts as cooked by the hash of its file, so with CRLF the same commit is
  "Cooked" on one system and "Needs cooking" on the other. A checkout from
  before that keeps its CRLF: `git rm -r -q --cached content && git reset -q
  --hard` with nothing uncommitted writes the files again.
- **`.graph` and `.subgraph` files are LF on every platform.**
  `serialize_graph` pins the newline, and `.gitattributes` has `eol=lf` for
  `content/` and the fixtures of `node_graph_types`, where all of them are. A file saved by a Windows
  build from before `96fb571` carries CRLF and fails the byte-for-byte tests
  on every platform. Find them with
  `git ls-files --eol | grep -E '^i/(crlf|mixed)'` and convert those files
  only with `sed -i 's/\r$//'` (never a wider list: a PNG contains `\r\n`).
- **`actions/cache` saves only when the job succeeds.** While `main` is red
  every run is a cold build (Linux 32 minutes, Windows 76, measured on
  #17 with both feature sets).
- **A PR that edits `ai-review.yml` is reviewed with the workflow token.**
  The Claude app gives no token to a workflow file that differs from the
  default branch. `preflight` sees that answer and the reviewers run with
  `github.token` instead (seen on #17). Their comments come from
  `github-actions[bot]`, and events made with that token start no workflow,
  so `ai-fix.yml` does not run: act on those comments by hand.
- **The fixer has no such fallback.** A push made with the workflow token
  would not start CI. If the app refuses a PR that edits `ai-fix.yml`, the
  fixer exits green without fixing (expected from the action's source, not
  observed).
- **Both AI workflows decide whether to run in
  `.github/scripts/claude-app-probe.sh`.** To test a change, run it with a
  fake `curl` first on `PATH` that returns each response the exchange can
  give (200 with a token, 401 "not installed", 401 "workflow validation",
  5xx, a network failure) and check `enabled=` and `use_workflow_token=`
  in `$GITHUB_OUTPUT`. It must exit 0 on every one of them.
- **`CARGO_INCREMENTAL` must match between `ci.yml` and `ai-fix.yml`.** The
  fixer restores the Linux job's cache, and cargo keeps separate artifacts
  for each setting, so a mismatch rebuilds every workspace crate.
- **A dependency update has to build on a clean machine.** Look at the new
  packages in the lockfile diff: a crate's defaults can grow a system library.
  Kira 0.12.6 wants D-Bus on Linux for the audio thread's priority, so
  `engine/Cargo.toml` names its features one by one. A default can also become
  a feature: without `cpal-realtime` Windows would lose that priority.
- **`scripts/check_advisories.sh` checks every lockfile we build with** against
  rustsec.org; `advisories.yml` runs it every Monday. What `deny.toml` ignores
  has a reason beside it. For one package: `cargo update -p <name>`, with
  `--manifest-path server/game_module/Cargo.toml` for the server.

## Headless Gotchas (M11.2)

- **Run it.** `cargo run -p game_client --features asset-disk -- --headless --scene
  scenes/locomotion_demo.scene --frames 120 --capture out --capture-frames
  0,60,119 --validate`; add `--features editor` for the editor. Other flags:
  `--size WxH` (1280x720), `--dt` (1/60), `--seed` (0), `--debug-view normal`
  (one target instead of the picture, see *Debug Views*). The binary is called
  `game`. Run it from the repository root: `content/` is found from the
  working directory.
- **The machine needs two packages** on Ubuntu: `mesa-vulkan-drivers`
  (lavapipe) and, for `--validate`, `vulkan-validationlayers`. A windowed run
  under `xvfb-run` also needs `libxkbcommon-x11-0`.
- **A test that skips without a GPU can skip forever.** The two render-thread
  tests asked for `khr_swapchain` on an instance with no surface extension,
  so device creation failed and both printed "skipping" and passed on every
  machine from the day they were written. Every test that needs a device
  fails instead of skipping when `CRUSTY_REQUIRE_GPU_TESTS` is set, as in the
  local gate and in CI. `gpu_context::skip_device_test` does that: call it
  instead of printing "skipping" (`GpuContext::for_tests` does). `crusty-gui`
  cannot depend on the engine, so `harness_or_skip!` has its own copy.
- **New wall-clock reads break captures.** Use `utils::clock::now()` and
  `clock::elapsed(t)` for anything a user can see (toasts, fades, hover
  delays); they follow frame time in a headless run. Keep `Instant::now()`
  for measuring how long work took.
- **New random ids go through `utils::run_seed::new_uuid()`**, not
  `Uuid::new_v4()`.
- **Never sort or batch by an address.** `Arc::as_ptr` differs between runs.
  Number things by their first use, or by an index that stays, as
  `render_loop.rs` does with submeshes.
- **A new user file needs the `user_files::ignored()` check** in both its
  loader (return the default) and its saver (return `Ok(())`). Otherwise a
  headless run reads someone's settings or rewrites a tracked file.
- **Background work must be able to finish inside the frame.** A worker
  whose result lands "when it is ready" makes the frame it lands on differ
  between runs. Give it a `synchronous` switch like the streamer's.
- **The render thread answers every headless packet**, whatever path the
  frame takes: `FrameAck` sends from `Drop`. A path that returns early
  without calling `ack.fail(...)` reports success, so call it wherever a
  frame is abandoned.
- **`PresentSrc` needs `khr_swapchain`.** Any render pass that ends in it must
  be optional, or a headless device cannot build the renderer.
- **`gpu_memory_bytes` is logical, not driver memory.** It adds what was
  asked for (buffer size; texels times bytes per texel). It will not match
  a driver's or a profiler's number, and that is the point: it is the same on
  every driver. Anything sized from a device limit breaks that; the skinning
  rings round to 256 bytes for this reason. So does a buffer that follows the
  length of a text: the name of a key or of a font is not the same on every
  system, so the UI's vertex buffers grow in powers of two.
- **Allocate through `GpuContext::memory_allocator`.** A second allocator's
  buffers are not counted. `crusty-gui` renderers take the engine's through
  their `with_allocator` constructors.
- **The headless editor shows the built-in layout**, not
  `editor_layout_crusty.ron`, which opens a graph tab over the viewport.
- **`--frames` and the other headless flags are an error without
  `--headless`**, so a typo cannot open a window that never closes.


## Visual Verification Gotchas (M11.3)

- **Run it.** `cargo xtask verify` runs every scenario; `cargo xtask verify
  greybox` runs one. It builds the client itself, once per feature set. It
  exits 0 when everything matches, 1 when a scenario failed and 2 when it
  could not compare at all (bad arguments, a failed build, another driver).
- **Look at a failure.** The output folder is printed at the end
  (`target/visual/` unless cargo's target directory is elsewhere). For a
  frame that differs it holds `frame_NNNNN.png` (what was drawn),
  `frame_NNNNN.expected.png` (the golden) and `frame_NNNNN.diff.png`
  (differing pixels in red). In CI they are the `visual` artifact of the
  failed run.
- **Add a scenario** to your track's file in `tests/visual/`, run
  `cargo xtask verify --bless <name>`, look at the capture, and commit the
  new folder under `tests/visual/golden/`. A scene that only a test needs goes
  into `tests/visual/project/`, with `project` in the scenario: in `content/`
  the editor would list it, in the goldens too.
- **A scenario with a server** (`server: {"<SQL>": "<rows as JSON>"}`) runs only with `cargo xtask verify --server`,
  which runs no other. Each one gets a server on a free port, with the module, the world and the abilities of this
  checkout, and is the server of the editor's Play settings. The run works on a copy of the project, publishes
  what it saved there, and then the database has to give those answers and still have the same module. It needs `spacetime`, so CI does
  not run it: run it after a change to the table editor, `publish-data` or the abilities on the server. The path of the checkout must have
  no space in it.
- **`--bless` does not get past everything.** A counter above its scenario's
  `limits`, an image that differs from the scenario in `golden_of` and one that
  looks too little like the scenario in `similar_to` still fail, and so does
  a `trail`.
- **What anti-aliasing is held to is `--supersample`.** It draws each captured
  frame 16 times, at the centres of a 4 x 4 grid in the pixel, and takes the
  mean before bloom and tone mapping. It is one frame, not a frozen game: the
  render thread draws one packet again and again, and moves the particles in
  the first drawing only. A new step that goes on from frame to frame needs
  the same (`sample` in `DeferredRenderer::render`).
- **The similarity of a whole picture says little about anti-aliasing.** Flat
  areas are alike in any case: without any, `reference_ssao` has 0.998 with its
  reference, `greybox` 0.999 and `wires` 0.986. At the edges alone they have
  0.969, 0.971 and 0.926, so give `similar_to` its `edges`. A limit that the
  picture without anti-aliasing would pass too fails the scenario.
  What a scenario is held to in `similar_to` or `trail` must have the same
  arguments, but for `--supersample`: at another hour or speed the pictures say
  nothing about edges or trails.
- **Bless only what you meant to change.** `--bless` replaces every golden
  that differs, so name the scenarios. A PR that blesses shows the before,
  after and difference images in its description: after a bless they are the
  `.expected.png`, `.png` and `.diff.png` files in the output folder.
- **Images must match exactly.** A scenario has no tolerance unless it sets
  one. The `crusty-gui` tolerance (2 per channel, 0.05% of the pixels) would
  let a 2% change of the ambient light through: that change moves no channel
  by more than 2.
- **lavapipe is held to SSE4.1, and that is what makes exact possible.** It
  compiles shaders for the host CPU. With AVX and FMA, GitHub's Intel
  runners and its AMD ones round about 1% of the pixels one level apart, so
  the Linux check passed or failed with the CPU it was given. `verify` sets
  `GALLIUM_OVERRIDE_CPU_CAPS=sse4.1`; with it an Intel Xeon 8573C, a Xeon
  6975P-C, an AMD EPYC 7763 and the agent machine's Ryzen 7 9700X write the
  same bytes. A capture made by hand without that variable will not match
  the goldens. `verify` prints the CPU model so that a machine that
  disagrees can be named.
- **lavapipe can corrupt its own heap with `LP_NATIVE_VECTOR_WIDTH`** (Mesa
  25.2, seen as "double free or corruption" or "invalid size (unsorted)"
  before the first frame; CRU-255). For each shader that it compiles it sets
  the width to that of the CPU (128 with SSE4.1), reads the variable, and
  sets it to 256. A draw in another thread in between takes a buffer that is
  too small for the vertices. Nor does its shader cache tell the widths
  apart, so a run with 128 must not use the cache of runs with 256, or each one
  after it crashes. `verify` has a cache of its own for each run. It
  still asks for 256, or every golden would be another: it happens about once
  in some hundred runs, and more in a large world. So `verify` starts a
  scenario again, three starts at most, if a run looks like exactly this: on
  Linux, SIGABRT, one of the lines of `BROKEN_HEAP` as the last one, and
  nothing captured yet. One that saves files or has a server starts once. The
  log says `started again` with the line. A heap that our own code breaks that
  early can look the same: if that is in each run, or on one branch only, look
  into it. `fly` compares no picture
  and uses AVX, which is 256 wide without the variable. Do the same for a run
  by hand.
- **The goldens belong to one Mesa package.** `reference.json` records it.
  When Ubuntu publishes a new `mesa-vulkan-drivers`, `verify` stops with
  "this machine renders with …" on whichever machine upgraded first. Upgrade
  the other one, run `cargo xtask verify --bless` with no scenario names
  (a bless of some scenarios is refused on a new driver, because the rest
  would keep the old driver's pixels; `reference.json` is rewritten at the
  end, and only when every scenario was blessed), and open a PR that
  contains nothing else. Its Linux job should be seen to pass on an Intel
  and on an AMD runner: `GALLIUM_OVERRIDE_CPU_CAPS` is a Mesa debugging
  variable, and a release that drops it brings the vendor difference back.
- **`verify` builds the standalone client with `--workspace`**, as CI does,
  not with `-p game_client`. The two resolve different dependency features,
  so `-p` would compile the engine a second time. Both builds draw the same
  pixels.
- **`debug/game` is the last feature set built.** `verify` builds before it
  runs each group of scenarios and runs the binary cargo reports, so do not
  run another cargo build of the client in the same target directory while
  it is running.
- **A counter that depends on the driver cannot be a golden.** `verify`
  compares counters exactly on whatever system it runs on, Windows
  included, where it does not compare images. Keep new counters to things
  the engine decides (draws, triangles, logical bytes). The Windows CI job
  runs `verify` on lavapipe, where every counter equals Linux's.
  `ci_local.ps1` runs it on the developer's own GPU (equal on an RTX 5080,
  2026-12-26): a counter that differs there is a counter to fix, not a
  golden to fork.
- **The counters of what is seen come from the CPU's test,** and only in a
  captured frame: instances, triangles and the fingerprint. The GPU culls, and
  a driver may round otherwise at a frustum plane. `verify` prints how many
  instances of each view the GPU decided otherwise (`culling  frame N, …`), and
  the run fails above 0.1%, or if one is further than 1 cm from a plane.
- **`visible_fingerprint` says whether the same things are in view.** It is a
  sum over the entity, mesh path and submesh of everything the camera
  sees, so neither the draw order nor the way draws are put
  together changes it. When it changes and nothing in the scene did, culling
  did. Another component or entity in the scene can change entity ids, and
  with them the number.
- **Where images are not compared, a capture must still be drawn.** Off
  Linux `verify` checks that each captured frame has the scenario's size
  and is not one colour. Counters come from the CPU side of the renderer,
  so without this a device that drew nothing would pass.
- **A test that needs files only on one system leaves dead helpers on the
  other**, and clippy runs with `-D warnings` on both. `xtask`'s image tests
  take the "compare images" switch as an argument for that reason.

## Replay Gotchas (M11.4)

- **See what a script can click.** `cargo run -p game_client --features
  editor -- --headless --scene scenes/locomotion_demo.scene --frames 5
  --dump-ui ui.json` writes the widgets of the last frame: `path`, `kind`, `rect` (`[x, y, width,
  height]`, the visible part), `text`, `enabled`, `focused`, and `checked`
  and `value` where the widget has them. Add `--replay` to dump a state that
  takes clicks to reach.
- **Write a replay** as steps tied to frame numbers; the step list and the
  frames each takes are at the top of `game_client/src/replay.rs`. Run it
  with `--replay file --capture out`, look at the captures, then add it to
  `tests/visual/infra.ron` and bless it.
- **A step acts on the frame before it.** Input of frame N is looked up in
  the tree of frame N-1 and takes effect in frame N. So assert a click's
  result a few frames after its last frame (a click is three frames: move,
  press, release), not on it.
- **Leave a gap after anything that opens.** A menu, popup or text field
  exists in the tree one frame after the press that opens it. A step that
  names it too early fails with "no such widget".
- **A failing step says what exists.** The error names the step, the frame
  and the nearest paths, and the run writes the last finished frame's tree
  as `ui.json` beside the captures: for an input step that is the tree it
  was looked up in. In CI it is in the `visual` artifact. The client exits
  with code 3 when its script stopped it.
- **Editing a value field is click, type, Enter.** A click turns a drag
  field into a text field with its text selected, so `Type` replaces the
  value and `Tap(key: Enter)` commits it. The path stays the same in both
  modes; the kind changes from `drag_value` to `text_edit`.
- **A focused widget takes the keyboard.** After a click on a button or in
  a text field, the editor's own shortcuts (Delete, Ctrl+Z) are held back
  until something else is pressed or the field commits.
- **Ctrl is either Control key.** Write `Tap(key: KeyZ, with: [ControlLeft])`.
- **Keys follow a US layout**, and a key sends no text while Ctrl, Alt or
  Super is held. `Type("text")` sends the text and its logical keys with no
  physical key: a text field and the UI's own single-key shortcuts (the
  viewport's Q, W, E, R) see it; gameplay and the editor's Ctrl shortcuts do
  not. Focus a field before typing into it.
- **A key held for no frame is refused.** `KeyDown` and `KeyUp` of one key
  on one frame, and `Type` while Ctrl is held, stop the replay at load or at
  the step: nothing would have seen them.
- **A widget needs a name of its own.** Its path is its scopes plus its
  label. With no label (or only a glyph such as `+`) it is `?<n>`, and two
  widgets with one label in one scope share a path. Both fail
  `game_client/tests/replay.rs`. Fix with `ui.name_next`, `ui.named` or
  `ui.named_field`; the `add-editor-panel` skill has the cases.
- **`AssertNamed` checks a panel where a replay stands.** It fails when a
  widget of the frame has no name or shares a path, and lists them with
  their kind and position. Put one after each thing the replay opens (a
  tab, a menu, a dialog): that is how the tests in
  `game_client/tests/replay.rs` cover every panel. It only sees what is
  drawn, so follow it with an `AssertWidget` on something the step was
  meant to open: a section a filter hides, or a tab that did not open,
  passes `AssertNamed` with nothing in it.
- **A name that changes with state is a bad name.** A header that counts
  its rows (`Shoot — 1 binding`), a tooltip that explains why a button is
  off, a play button's glyph: give those a fixed name with `name_next`. A
  combo box's id source is its name only when nothing else names it; in a
  field or after `name_next` it stays out of the tree, since an id source
  can hold an `Id`.
- **Every name is one segment** (trimmed, `/` becomes `|`), whether it is a
  label, a scope or a name given with `name_next`, so a name that comes from
  data needs no escaping. Group the parts of a row with a scope:
  `ui.named`, or `ui.record_scope` … `ui.end_scope` when the row is itself
  a widget.
- **A region and its widget are one entry.** `ui.interact(id, rect)` adds a
  region; a `ui.record` or `ui.record_scope` with the same `Id` later in the
  frame completes that entry with its kind, text and state.
- **Not every pixel that reacts is in the tree.** Window title bars and
  resize grips, table column borders and the stepper ends of a value field
  are not: drag those by position (`MoveTo(At(x, y))`).
- **A name given to no widget fails the run.** `name_next` followed by a
  widget that is drawn only sometimes leaves the name waiting. Put the
  `name_next` inside the same condition as the widget.
- **Never put an `Id` in a path, a dump or a message.** `Id` is hashed with
  a seed drawn per process, so it differs between runs.
- **Hierarchy rows are `entities/<name>`**; a second entity of the same
  name takes the first free `<name>#n`, in row order (an entity named
  `Player#2` keeps its name wherever it stands; the next `Player` is
  `Player#3`), and a name with nothing to read is `unnamed`. Graph nodes
  follow the same rule in node-id order, and a folder is a row as any other: it is
  `crusty_gui::ui_tree::unique_segments`. A row's parts are under it: `entities/Player/expand`,
  `/visible`, `/locked`, `/rename`, and its context menu's items
  `entities/Player/context/Delete`.
- **Scrolled away is not missing.** A hierarchy row, an asset or a graph
  node outside the visible part of its panel is in the tree with an empty
  rectangle: `AssertWidget` finds it, and a click fails with "it is out of
  view". Bring it into view first: type in the panel's search field, press
  `F` or `Home` on a graph canvas, or `MoveTo` a row that shows and
  `Scroll`.
- **A context menu's items are under `context`**, in the scope it was
  opened from.
- **Table rows are `row<n>` by index unless the panel names them.** A sort
  or a filter moves what `row3` holds, so a replay that clicks into a table
  needs `TableBody::rows_named` (the row's own data as its name), as
  hierarchy rows are named by their entity.
- **A color swatch is the field's widget** (`Light/Color`, value `#rrggbb`);
  the picker's controls are under it once it is open
  (`Light/Color/hue`, `/saturation`, `/swatch0`, the channel fields `/r`,
  `/g`, `/b`, `/a` and `/hex`).
- **Moving a panel keeps its paths, not its neighbours'.** A panel's
  widgets and its tab keep their paths wherever it is docked. A dock
  splitter (`dock/split/<a>+<b>`) and a leaf's hide-tabs button are named
  by the panels beside them, so those change with the layout.
- **A replay saves only in a copy.** `verify` fails a scenario after which a
  file under `content/`, or a `.ron` file in the repository root
  (`project.ron`, the layout and window files) changed, and names the
  files. The user files are already never written headless, and a headless
  editor refuses to start a build. To save, give the scenario
  `writes: ["content/scenes/new.scene"]`: it then works on a copy of the project
  in `target/visual/project-copy`, and has to write these files and no others. A name
  with `/` at its end is a folder, for collision, which every scene save cooks.
- **The standalone HUD takes no input.** It has no interactive widget, so
  `StandaloneApp::handle_input` feeds only the game. A HUD button will need
  the HUD's `handle_input` called there first.
- **`ViewportClick` clicks what is in front of the world position.** The
  position is only projected into the viewport panel: something nearer takes
  the click, and so do the tools and the compass that float on the picture.
- **There is no raw mouse-look step.** A headless standalone run never
  captures the cursor, so raw motion would be ignored there.
- **Open a document from the Assets tab.** It is in front in the Scene
  layout, so do not click `status/Assets` first: that hides the panel. Type
  part of the file name into `dock/assets/search`, then
  `DoubleClick` the asset. Assets and folders are named by their path
  under `content/`: `dock/assets/items/graphs|runner_demo.graph`,
  `dock/assets/folders/graphs`. A narrow panel has no folder tree: only there
  are the folders among the `items`. The tab is then
  `dock/graph:graphs|runner_demo.graph`. `default.input` opens Project Settings.
  Or by the command palette: `Tap(key: KeyP, with: [ControlLeft, ShiftLeft])`, the name, Enter.
- **At 1280x720 the bottom panel covers the end of a long Hierarchy.** Scroll
  to the row, or start with `Tap(key: Space, with: [ControlLeft])`, which
  hides the panel.
- **Graph nodes are `nodes/<title>`**, with `#2`, `#3` for a title another
  node has, counted in node-id order; titles are compared as the segments
  they become (`A/B` is `A|B`), and a node called `Foo#2` keeps its name.
  A transition is `<from> -> <to>`, a reroute `reroute`. Pins are
  `nodes/<title>/in/<slug>` and `/out/<slug>`; the constant of an unwired
  input and a property row are `nodes/<title>/values/<slug>`. A title made
  from the node's settings (`Get Speed`, `Timeline: duck_hop`) changes when
  they do. `node_scope`, `pin_scope`, `payload_scope` and `values_scope`
  in `graph_editor_crusty.rs` define the scheme.
- **A node is clicked on its header.** That is where a press selects and
  drags it. A node whose header lies under another node is out of view.
- **A large graph opens on its first event.** With no remembered view all of
  it is shown where that fits at 60% zoom or more, else its first event near
  the upper left at 80%, so a node further on is out of view. Select one and
  `Tap(key: KeyF)` to frame it (the pointer must be over the canvas, which a
  click on the node ensures); `Home` fits the whole graph. Below 80% zoom the fields give way to a block with the node name.
  Below 35% the pin rows disappear. The first frame
  after a tab opens still has the unframed view: leave two frames.
- **Keep the pointer off a node for a capture.** A hovered header shows a
  tooltip after a moment. `MoveTo` a toolbar button first.
- **Undo follows the focused panel.** Ctrl+Z reaches a graph only when the
  graph tab or one of its side panels was clicked last. Click the canvas
  (`…/background`) before `Tap(key: KeyZ, with: [ControlLeft])`. That
  click lands in the middle of the canvas, on whatever is there: a node
  there is selected by it, a wire's menu opens on a right click. For a
  spot that is surely empty, use `MoveTo(At(x, y))`.
- **Shift with a letter is not a shortcut the editor hears.** A shifted
  key arrives as the capital (`C`), from a keyboard as from a replay, and
  the keymap's bindings are lower case (`Shift+C`, the graph's comment and
  align keys), so they never match. Found here, not fixed.
- **One tab can hold two canvases.** A transition's rule opens over the
  state machine: its widgets are under `…/rule/`, the machine's stay
  where they were. The breadcrumb (`…/breadcrumb/<file>`) leads back out.
- **A dock tab is moved in single steps**, as a hand moves it:
  `MoveTo(Widget("dock/tabs/hierarchy"))`, `MouseDown(Left)`, `MoveTo`
  anything off its tab bar (this picks the tab up), then two frames later
  `MoveTo(Widget("dock/drop/inspector/south"))` and `MouseUp(Left)`.
  `Drag` cannot do it: its target is looked up before the tab is picked
  up, and it says so.
- **Drop targets exist only while a tab is carried:**
  `dock/drop/<first tab of the leaf>/tabs|center|north|south|east|west`,
  for every leaf, though the compass is drawn only in the leaf under the
  pointer. A document strip with no tabs is `dock/drop/strip`, and a leaf the
  tab may not join has no `tabs` and no `center`. A target is the part of its button below the leaf's tab bar,
  because a release in the tab bar docks as a tab: with the editor's 30 px
  bar, `north` shrinks in a leaf under 186 px tall and is gone at 110 px. The centre of a panel is the
  `center` target: release somewhere else to leave a tab undocked.
- **A carried panel is `dock/ghost/<tab>`.** It is drawn under the pointer
  for those frames, and its widgets are not at `dock/<tab>` until it docks.
- **A tab dropped on no target stops a headless run.** It would become a
  window of its own, and there is none to open. The viewport tab goes back
  into the dock instead, as it does with a window.
- **`DropFiles(["content/Defeated.fbx"])` drops files on the window.** A
  model file opens the Import dialog and copies nothing until Import is
  clicked. Any other file is copied into the folder the Assets tab shows at
  once, which `verify` reports as a change.
- **`ShowBuild(Running)` shows the Build Game window as in a build.** Also
  `Stopping`, `Stopped`, `Ready` and `Failed`. A headless editor builds nothing, so these states have no other
  picture. The step only works there.
- **`Replace(file: "content/prefabs/a.prefab", with: "new.prefab")` is another program that saves a file, and `Delete(file: …)` one that deletes it.** A headless
  run watches no files, so writing one from outside changes nothing in it. Use them in a project of the test's own, or in a scenario that names the file in `writes`.
- **The Inspector's filter matches rows, also those inside a value, and whole
  components.** A filter that matches nothing hides every section; Add is
  beside it and stays.
  The Inspector test types one, adds each component type, then clears it.
- **What a capture must not show.** The Profiler (real timings) and the
  Assets list view (file dates). The Assets grid, the graph canvases and
  the animation Preview are the same in every run: the grid is ordered by
  name and then path, and the Preview plays on the fixed time step.
- **What no test opens.** Their hand-drawn parts were given names by
  reading the code; nothing checks them.
  - A plugin's panel: no plugin registers one in an `editor` build. The test
    for it needs `--features editor,dev_nodes`, which the gate does not
    build: `cargo test -p game_client --features editor,dev_nodes --test panels`.
  - The Animation Player in the Inspector: no entity of the test scene has
    one.
  - In the graph editor: the questions before the fields of an event change,
    and before the unused nodes are purged.

## Smoke Test Gotchas (M11.5)

- **Run it.** `cargo xtask smoke` builds the game and the editor and runs
  the game, the game with a streamed world, and the editor in a window with
  `--smoke --validate`. It exits 0 when all passed, 1
  when a run failed and 2 when it could not run at all (a failed build, no
  `xvfb-run`). On Linux it needs `xvfb` and `libxkbcommon-x11-0`; winit
  loads the second at run time, so the build does not ask for it.
- **Read a failure.** The last 15 lines of the client's output are printed
  and the whole log is `target/smoke/<game|world|editor>.log` (in CI, the `smoke`
  artifact). The client's last line is `Error: smoke: …` and says which
  check failed: the window "stayed" its size, "no swapchain was made for
  it", "no frame was presented to it", "the render thread stopped", or the
  render thread's own first failure. In the `world` run also "no world was
  loaded to stream", "no cell of the world went out and another in", or
  `streamer:` with the streamer's first warning.
- **What it proves, and what it does not.** A window opens, a swapchain is
  made for it, the renderer follows a resize, the validation layer stays
  quiet, also about synchronisation (`LAYER_SETTINGS`), and the process exits by itself. It compares no image and uses the
  real clock, so it says nothing about what was drawn: that is `verify`.
- **It is not a replay.** `--smoke` refuses `--headless`, `--replay`,
  `--connect` and `--bench-secs`. Input in a window is still tested by
  hand.
- **A failure inside the render thread must go through `fault!`.** No
  logger is installed, so a bare `log::error!` there reaches nobody, and
  the main thread keeps submitting frames to a renderer that draws none.
  `fault!(health, …)` logs and records the message in `RenderHealth`, which
  the smoke test reads.
- **A driver does not have to say a swapchain is out of date.** On X11
  lavapipe says so on every resize. On Windows it never does: the old
  swapchain is stretched to the window, and the smoke failed there with
  "no swapchain was made for it". The render thread therefore compares the
  sizes itself (`outgrown` in `render_thread.rs`): when a packet's window
  size is not the swapchain's, it asks the window and remakes the
  swapchain if the window really has another size now. The packet's size
  alone would not do: it is a frame or two old, and remaking for it would
  drop every frame of a drag.
- **Present through `gpu_context::Presents`.** On an RTX 5080 the driver
  rejects the present that follows a resize as out of date. vulkano 0.35's
  `then_swapchain_present(..).then_signal_fence_and_flush()` then sends the
  rejected present twice more while it drops the futures, and the smoke
  failed there with `VUID-VkPresentInfoKHR-pImageIndices-01430`. The helper
  flushes the present before it attaches the fence. No CI job can show
  this: lavapipe does not reject that present.
- **Load Vulkan through `vulkan_loader::load_vulkan_library`, not
  `VulkanLibrary::new`.** On the Windows PC with the RTX 5080, 75 of 1,600
  processes (16 threads each) got `VK_INCOMPLETE` from it, and vulkano 0.35
  returns that as an error. One more try worked every time, after at most
  86 ms. Turning the overlay layers off did not help, and why the loader
  says it is not known (CRU-165).
- **Under Xvfb the window gets exactly what it asks for.** No window manager
  runs there. `xtask` sets `WINIT_X11_SCALE_FACTOR=1` (the virtual screen
  reports no physical size) and removes `WAYLAND_DISPLAY`, so that a run
  inside a desktop session does not open on the real screen.
- **A hung run is stopped after 180 s** with everything it started: the
  client and `Xvfb` share a process group with `xvfb-run`. The group is
  killed with `kill -KILL -- -<id>`; without the `--`, Ubuntu's `kill`
  takes the negative id for an option, kills nothing and exits 0.
- **"It wrote nothing" means the project's files:** `content/` and the
  `.ron` files in the root, the same set `verify` watches. A file written
  elsewhere is not seen.

## Windows Harness Gotchas (M11.5)

- **A headless editor commits about 1.2 GB, so the tests run 8 at once.** One
  per test thread took 34 GB on the PC with 32 threads and a commit limit of
  74 GB. When Windows refuses to commit more, no message says so. A client ends
  with `0xC0000005` inside `nvoglv64.dll` while it makes the device, with
  `0xC00000FD` (a stack that cannot grow) or `0xC0000409` (Rust's own
  allocation failed), or it waits in vain for its render thread (CRU-235).
  Start clients through `client()` in `game_client/tests/common`: its `output`
  and `spawn` wait for a place, which a started client has until it is dropped.
  It counts within one test program: two gates at the same time need twice the
  memory.
- **The hosted Windows runner has no GPU.** `scripts/ci_install_vulkan.ps1`
  gives it one: the LunarG SDK (the loader, which the installer puts in
  `System32`, and the validation layer) and Mesa's lavapipe from
  `pal1000/mesa-dist-win`. Both are fixed versions, checked by SHA-256 and
  kept in a cache of the job, so most runs download nothing. The cache is
  keyed on the script: any edit to it downloads both again.
  The Mesa version is the Linux reference's (25.2.8); its LLVM is not
  (21.1.7 against 20.1.2).
- **Raise the SDK or Mesa in a PR of its own.** A newer SDK brings a newer
  validation layer, which can report errors the old one did not; a newer
  Mesa is to Windows what a Mesa update is to the Linux goldens.
- **The driver is registered in the registry, not named in a variable.**
  The loader ignores `VK_DRIVER_FILES`, `VK_LAYER_PATH` and their `ADD`
  forms in an elevated process, and every step of a hosted runner is
  elevated. `HKLM\SOFTWARE\Khronos\Vulkan\Drivers` is what it reads there.
- **The script ends by checking what the engine will find:** lavapipe as
  the only device, the validation layer, and `vulkan-1.dll` in `System32`.
  Otherwise a run on another device could pass: `verify`'s counters match on
  any.
- **The script exports `VULKAN_SDK`,** for what the installer writes to the
  machine's environment does not reach later steps, and the tests of the
  shader reload need the SDK's `glslc`. The build itself does not read it.
- **What a Windows pass proves.** The client starts and finishes headless
  and in a window on a real Vulkan loader, the validation layer stays
  quiet, every capture is drawn at its size, and the renderer's CPU-side
  decisions (the counters) equal Linux's. It proves nothing about pixels:
  images are compared on Linux only.
- **A path in a widget's name has `|` on both systems.** A name can be made
  from a path of the system, which has `\` on Windows;
  `crusty-gui`'s `path_segment` replaces `\` as it replaces `/`. A replay
  script therefore names the same widget on both.
- **The runner's screen was 1024x768 when this was written, and the window
  still opened at 1280x720.** The smoke shrinks from the size the window
  has, so a screen that did clamp it would not fail the run.
- **`taskkill /PID <id> /T /F` stops a hung run with what it started**; a
  test that only compiles on Windows covers it. Linux cannot compile that
  test: only the Windows job proves it.
- **`scripts/ci_local.ps1` ends with `verify` and `smoke`**, on the
  machine's own GPU. `smoke` needs the validation layer (the LunarG SDK)
  and opens two windows on the desktop for a few seconds each.

## Benchmark Gotchas (M11.6)

- **Run it.** `cargo xtask bench` builds the release client (minutes the
  first time) and runs every scene of `benchmarks/scenes.ron` 15 times, about
  14 minutes on the RTX 5080. It
  exits 0 when nothing is over a limit or nothing could be compared, 1 when
  something got slower, 2 when it could not measure. `--check` turns "not
  compared" into 2. The raw runs and `report.json` are in `target/bench/`.
- **The GPU must be free.** With a game running, one build differed from
  itself by up to 16%. On NVIDIA the bench asks `nvidia-smi` first and warns;
  `--check` and `--bless` refuse. It cannot see a game that starts later.
- **Why 15 runs and the fastest 2.** Measured on a quiet RTX 5080 with 7
  benches of one build (42 comparisons). On its fastest 2 of 15 times per
  frame no comparison fails; the widest spread is 3.2% at p50 and 4.7% at
  p99, both of recording. On the faster half 16 fail, all of them on the
  composite pass: each run of the client gets it at either 8.8 or 10.9
  microseconds, like a coin toss, and keeps it. One job in several hundred
  can still see fewer than two fast runs; run it again.
- **`--check` ignores a difference under 0.005 ms,** a real one too: a pass of 0.015 ms may
  get a third slower, so look at the printed times after a change to a small pass. The cull takes about 0.015 ms, and each
  run gets it at one of three levels, 0.002 to 0.004 apart. How many of the 15 runs get the
  lowest one moved its p50 by up to 0.002 ms, 14%, between benches of one build.
- **What it does not see.** A stall that comes at random, or a slowdown that
  leaves two runs of 15 alone, because only the fastest count. Contention
  between the main and the render thread, because a headless frame waits for
  the one before it: these times are lower than the game's.
- **The GPU does not lower its clock.** In lock step it is idle most of the
  time (0% load at the median), and still stayed in P0 at 2655 MHz or more.
- **A pass's time can hold a neighbour's layout change.** vulkano writes a
  barrier at the last place that had to wait, not at the pass that needs it.
  When a pass gets slower and its code did not change, look at the images the
  passes after it use. The frame's sum does not have this problem.
- **No command buffer that only writes a timestamp may come last.** vulkano
  asks the buffer before the last one about every image and does not look
  further back, so the frame fails with "unexpected image layout". A mark
  goes at the end of the buffer whose work it closes; one before all others
  is fine.
- **A scene must not stream while it is measured.** Headless streaming reads
  the disk inside the frame. The world loads around the camera, so a camera
  path stays inside the cell it starts in. The three scenes of the big world stream all the same, in under a hundredth
  of their frames, so that p99 leaves those out: keep it so when their `args` change.
- **"The runs differ in frame N"** means two runs drew different things:
  something in the scene does not follow the fixed time step or the seed.
- **A baseline is one machine's, and one set of scenes'.** Device, driver and
  CPU must all match, and so must a scene's entry, its preset, its replay and
  its camera path, and the rule that combines the runs. After a driver
  update or a changed scene, `--bless` again, in a commit that says so. Only an RTX 5080 can.
- **A timed run records no UI tree**, so a bench replay can send keys but
  cannot name a widget.

## Renderer Comparison Gotchas (M14.1)

- **Changing a bench world breaks the comparison with every earlier number.**
  The generator, the files in `content/scenes/bench/`, both camera paths and the
  generator's fixed `SEED` (not `--seed`) decide what the numbers mean; a test
  pins the world's hash. Bless `verify` and `bench` again after a change.
- **The renderer before M14 is the tag `pre-m14`.** Its images and counters were
  in `tests/visual/pre-m14/` until M14 was closed and are in the history.
- **Compare record time in one session.** Build the old commit and measure it
  twice beside the new one; the committed baseline is for `bench --check`.
- **A frame of `bench_100k` takes about half a second** in a debug build on
  lavapipe, most of it shadows. Keep the captured frames few.

## Command Palette Gotchas

- **A command is a line in `command_palette/commands.rs`**, in the order that the palette lists them in,
  with an `EditorAction` that `handle_editor_action` does. Its id is in the user's preferences: never
  give it to another command. What is in the menu bar already is `EditorAction::Menu(…)`.
- **When it would do nothing, `App::why_not` says why**, and the palette shows that instead of its keys.
  Do not add one that only tells the user that it is not built. `why_not_in` has the reasons of the
  document in front, `why_not_in_scene` those of the scene. The Edit menu goes by the same
  `App::edit_menu_of`: change what a document can do there, not in one of the two.
- **It is open for one scene** (`palette_scene`): when another one comes in front, it closes, because its
  entities are gone.
- **The key that opens it is taken before the panels are drawn**, so `CrustyGui::expect_popup` keeps the
  keys of that frame from them.
- **A kind of asset that no editor opens** is shown in the asset browser (`App::open_asset`).

## Debug Views (M15.1)

- **Keys 2 to 9** with the pointer over the editor's viewport (0 goes back), the command palette's
  "Debug View: …", and `--debug-view <name>` in a headless run show one
  target instead of the picture. The names are in `DebugView::ALL`.
- **A byte in the picture is the value times 255,** except in the albedo view, which
  shows colours. So a capture can be measured (in the editor without the grid, which
  is drawn over the view). `debug_view.frag` says what each
  channel is: velocity is grey where nothing moves, and 32 pixels are full scale.
- **The occlusion view computes occlusion** even when the settings have it off. The
  lit picture is then not computed at all, so do not take timings with a view on.
- **Lights per Cluster** goes from black over blue (16), green (32) and red (48) to white
  (64 and more). The squares are the tiles, the steps along the ground the slices.
- **A new view** is a variant with an entry in `DebugView::ALL` (name and label; the
  palette commands come from the list), a case in the shader and a key at the same place
  in `input_handler::DEBUG_VIEW_KEYS` and `command_palette/commands.rs::VIEW_KEYS`. One of a new target also needs that target in
  `PassInputs`, in the pass's `rebind` and in the reads it declares to the graph. The
  shader has the frame's uniforms and lights in set 1.

## Build Directory Gotchas (M12.2)

- **`target/` grows with the number of configurations, not of builds.**
  Rebuilding a crate after a source edit replaces its artifacts. A change of
  features, profile, toolchain or resolved dependencies writes new ones
  beside the old for every crate it affects. `cargo test` and `cargo clippy`
  add their own. A build script's `OUT_DIR` keeps files the script no longer
  writes. Cargo deletes none of this by itself.
- **To prune:** `cargo clean --workspace` removes the debug artifacts of the
  workspace's own crates and leaves the dependencies compiled. Add
  `--profile` or `--target` for the release and WASM ones. `cargo clean`
  removes everything. All of them take `--dry-run`.
- **Debug builds have line tables only**, and dependencies have no debug
  info. Backtraces show file and line in the workspace's code, but a debugger
  shows no variables. For one build with them in the workspace's code:
  `CARGO_PROFILE_DEV_DEBUG=full cargo build -p game_client`. That leaves a
  full-debug copy of the workspace's crates beside the normal one;
  `cargo clean --workspace` removes both. The workspace's own build scripts
  and proc macros need `CARGO_PROFILE_DEV_BUILD_OVERRIDE_DEBUG=full` as well.
- **To step into a dependency** (Rapier, vulkano), its debug info has to be
  asked for too, which compiles every dependency again: `cargo build -p
  game_client --config 'profile.dev.debug="full"' --config
  'profile.dev.package."*".debug="full"'`.

## Vulkan Device Gotchas (M12.4)

- **To use a new device feature, add it to `device_caps::REQUIRED`** after
  checking that a GTX 1060 has it (its report is in `COMPLETED.md`, M12.4); one
  it lacks goes to the owner. For an optional feature, add a field to
  `DeviceCaps`, and enable it in `create_logical_device` only where present.
- **Some missing features are reported by nothing.** Indexing a texture array
  by a push constant needs `shaderSampledImageArrayDynamicIndexing`, but the
  compiled shader does not say so, and vulkano and the validation layer stay
  silent.
- **`PhysicalDevice::api_version()` can be lower than the driver's version**,
  which is `properties().api_version`. `check_support` in `device_caps.rs`
  says why.
- **vulkano's `mesh_shader` feature is also set for NVIDIA's older extension.**
  Check `ext_mesh_shader` too.
- **One storage buffer descriptor covers at most 128 MiB on lavapipe, and a
  GTX 1060 makes at most 4,000 samplers.** `renderer.gpu.caps` has both
  limits. Its texture count is an upper bound: before sizing a bindless array,
  ask `Device::descriptor_set_layout_support` about the real layout.
- **Memory the CPU writes is not written again while a queued packet or a
  frame on the GPU can still read it:** uniforms, instances, staging memory,
  material parameters. Make a new buffer, or a ring of regions. How many depends
  on who writes. The render thread needs one for each of its 3 fence slots,
  because it frees a slot before it records into it. The main thread needs one
  more, like the palette ring's 4: a slot is freed only when the next packet
  arrives, and with 3 regions the main thread would wait for a packet it has
  not sent yet. Nothing reports a mistake. The render
  thread signals a frame finished right after the flush, so vulkano sees no
  conflict although the GPU still reads, and a headless run waits for each
  frame, so `verify` cannot show it. It shows on a real GPU, as a late camera
  or a broken mesh. Test the code that hands out the regions.

- **What is written once and read for many frames gets an owner,** which a packet
  or a `PreviewPass` holds by `Arc`: the render thread drops a packet only after
  its fence. `MeshGeometry` is one, and whoever draws a mesh holds it until the
  GPU is done. Its range of the shared block goes to the next mesh as soon as the
  last holder drops it. vulkano keeps the block alive, not the range, so a holder
  that lets go early draws another mesh's triangles, and nothing reports it.
- **A copy needs no barrier of yours.** vulkano starts every command buffer with
  one for each buffer range it uses, against all that was submitted before to
  the queue. That holds for what vulkano records and tracks itself; it does not
  order the CPU's writes, which the rule above is about.

## Texture Gotchas (M16.5)

- **A cooked normal map has no blue.** BC5 stores two directions and the shader
  works out the third, for pictures that are not cooked as well. The flat
  default normal is (128, 128), a hair off straight, so its `z` is a hair under
  1: single pixels of untextured scenes differ by 1 of 255 for it.
- **What a texture holds is decided by the slot of the material,** so the same
  file can be cooked twice. In the pak its entry is `<path>#color`, `#normal`
  or `#data`; look one up with what the slot holds, never by the path alone.
- **Average colour in light, not in the bytes of the file.** Bytes are sRGB, and
  their average is too dark: a far checkerboard would dim as it gets smaller.
- **`f32::powf` is the system's own on Linux and on Windows,** and the last bit
  differs. What must be the same bytes on both uses `libm`.
- **The sizes of block-compressed levels are rounded up to whole blocks.** The
  levels of 2×2 and 1×1 still take one block each.

## Light Reference Gotchas (M20.1)

- **The sun gets into a closed room today,** through walls of 20 cm. The shadow's filter is 8 texels wide, and from the second cascade on that is more than the wall.
  Of the light on open ground (the sun and the sky), on average and at the worst point of the room:

  | Hour | Camera inside | 30 m away | 100 m away |
  |---|---|---|---|
  | 7:00 | 0 | 0.9%, 147% | 9.0%, 290% |
  | 9:00 | 0 | 0.4%, 42% | 5.0%, 94% |
  | 12:00 | 0 | 0.1%, 28% | 2.9%, 69% |
  | 15:00 | 0 | 0.4%, 42% | 5.0%, 94% |
  | 17:30 | 0 | 1.1%, 211% | 11.4%, 403% |

  Where the room stands on the grid changes hardly anything. It is more than 100% as a wall that faces a low sun gets more light than flat ground. The points lie along the corners
  of the room. The table comes from `cargo test -p rust_engine --lib what_the_suns_shadow -- --nocapture`. It is written down and not held.
- **Irradiance is given over π,** so a value compares with `indirect_light` directly. A path tracer from elsewhere gives π times as much.
- **Two surfaces in one plane flicker on the screen, and in the tracer the first in the list counts** (up to 0.05 mm apart). Let boxes of different colours overlap by a centimetre instead.
- **A path that carries more than 5% of its light ends by chance only once in 100 times.** More often, and a white closed room needs many times the samples for the same noise.
- **The reference gives metal no light to send on.** In the frame, metal has only what it mirrors. They differ there for a reason.
- **Metal beside paint within one triangle of the ground,** or within one texture, has a wrong colour in the reference: the mean colour times the mean share that is no metal. Bright metal beside dark paint
  comes out too bright, the other way round too dark.
- **The rocks of the test scenes are copies of the big world's.** A test in `tools/big_world` says so when that makes other ones.
- **The camera path of the village is made by a test,** `the_camera_path_of_the_bench_goes_along_a_street`. When the village changes, the test fails with the new text of the file.

## Probe Gotchas (M20.5)

- **No sine, and no other function of the system's library,** in `crates/hearth`. Linux and Windows round them differently, and a cell has to give the same bytes on both. Roots and the four basic operations are exact. Two tests pin the bytes of cells by a hash:
  when one fails on one system only, look for such a function.
- **Corners and rays stay where they are in the world,** and are not measured from a cell's corner. Two triangles that share an edge have the same numbers for it only as long as nobody rounds them: one corner moved by 0.1 mm opens a crack. An edge may have a corner in its middle on one side only, as long as that is exactly in the middle: close to an edge the test goes on in `f64`.
  For a mesh this means that its corners are turned into places of the world once, and not once for each cell. 16 km from the origin an `f32` still has steps of 1 to 2 mm.
- **Ground and roofs without an underside are no solids.** The spike counted how often a ray comes out of something, and a single sheet counts as well: it kept half of the probes under the ground, and would have taken all of them below a tree of single leaves. So only what is closed counts: what is left of a mesh when
  every triangle goes that has an edge without a partner, again and again. A flag on a wall does not open the house, and a roof that is there twice counts once. A mesh with a hole in it, as a rock without a bottom, keeps the probes inside. They see only backs.
  What is lower than the terrain is under the ground, unless it has a floor below and a ceiling above, as a cellar. Without terrain the lowest surface that faces up is the ground, and the probes go up to the highest.
- **An empty child of a box has to be masked out.** Its box from infinity to minus infinity is hit by every ray, as the test for a box swaps the two.
- **What is more than 192 m from a cell throws no shadow into it,** also not on a place that a probe sees 190 m away. Every ray ends at that line, and not where a part of the scene happens to end, or a stone beside a tower would change the tower's shadow. In the village and in the flight 2 places in 10,000 at most are lit by that and should not be.
- **`a_cell_is_ready_in_time` holds the times,** and only runs when asked: `cargo test -p big_world --lib a_cell_is_ready -- --ignored --nocapture`, on a computer that does nothing else.

## Probe Light Gotchas (M20.6)

- **Light needs 24 to 40 frames to stand** after the hour, the sky or the probes have changed: each probe has its turn once in 16 frames, and each turn adds one bounce. What is measured after nine is not yet right. Only the sixteenths of the pool with new probes get 16 rounds in their first frame.
- **A frame that is recorded and not submitted never was.** `HearthPass::plan` goes on from the last frame that `frame_submitted` was called for. Whoever adds state to the pass keeps it in `Pool`.
- **A corner can be inside where no probe is.** In the floor of a room, or under it, no probe has a place, but the cubes over it do. When only places with a probe counted as inside, all of the sky's light came into the closed rooms at the floor. So blocks under the ground have a record too.
- **The closest probes must not end at a wall.** The ring of 2 m probes goes two columns beyond what is built, and a cube above it, for that reason.
- **Which directions go through a window decides how bright the room is.** With the golden spiral of the spike, the same room came out 2% too dark to 86% too bright at 7 h, by how the 64 directions were turned against its window. So two houses that face different ways differed by as much.
  They stand in rings of four now, the same from all four sides: 13 to 19% too bright from 7 to 12 h, whichever of the four a window faces. Walls at 45° to the axes stay 60 to 90% too bright. Close to a room's own walls nothing but more directions helps.
- **One look at the sky for each direction** is enough. The mean over each one's piece of the sky changed the room with a window by less than turning the directions did, and made houses up to 19% too bright.
- **In a white room light from before takes long to go.** A test that changes the light takes the probes away and gives them anew, which lights them 16 rounds at once. After 24 frames the room was still 20% brighter than it ends up.
- **No `unpackHalf2x16` in a shader.** LLVM 20 crashes as it compiles that for lavapipe without F16C, which is what `verify` asks for, also where the branch with it is never taken. Every scenario crashed while every test passed, as tests have the features of the CPU that they run on.
  `GALLIUM_OVERRIDE_CPU_CAPS=sse4.1` and an empty `MESA_SHADER_CACHE_DIR` before a test show it. `unpackSnorm2x16` with one power of two for all numbers is as small and no less exact.
- **A probe sees what lies up to 2 cm behind the plane that it met.** With the 10 cm of the spike, walls under 7 cm let in up to 20% of the light outside, as the place asked for is 3 cm inside the room. Now walls of 2 cm hold, but for single spots at their corners (1% of the points). More than 2 cm is not needed: nothing got darker outdoors.
  Small round things can still have a dark place, as such a plane goes past them.

## Sky Light Gotchas (M20.4)

- **What is mirrored is one patch of the sky,** looked up once. That is off by 2 to 4% of the mean on average, and by as much as the whole mean for a smooth surface that
  mirrors the very edge of the horizon at a low sun: the patch is either sky or ground there.
- **A rough surface does not look where a mirror would.** It gets most of its light from straight ahead, so the lookup turns from the mirrored direction to the normal with the cube of
  the roughness. The usual formula (Frostbite's) is twice as far off with this surface model.
- **A rough surface may be lit from behind itself.** The table knows no surface, only a direction, so at a flat angle part of its blurred patch lies below the surface. In the default air
  it stays within the numbers above. Without any air, where the sky is black but for the sun's side, the worst place came out 71% too bright.
- **Add up the sky over cells that get smaller at the horizon, at the sun and straight above.** With as many directions spread evenly, the light from above was up to 11% too dark.
- **Half of above and below is not the mean of all directions:** it was up to 29% too dark, as the sky is brightest at the horizon. `SkyLight::all` is the mean.
- **The surface model loses light at a flat angle,** as it does for the sun: a smooth metal ball has a thin dark rim. `mirrored_share` is fitted to it, so change both together.
- **A metal needs no texture.** Without one the factor alone says how much is metal. Before M20.4 such a material was drawn as paint.
  A `.matinst` that leaves the factor out is no metal, whatever its base is.
- **At night metal is brighter than the sky it mirrors.** It gets the extra light too that all surfaces get so that one sees something; without it, it would be black.
- **The first and the last texel of the sky's pictures are its first and its last direction,** and not half a texel in from there. So a lookup goes from the middle of the one to the middle of the other: `(at * (size - 1) + 0.5) / size`. The writer and the reader have to agree on it.
- **A test of something else under a sky** calls `Stage::leave_out_indirect_light`, or the sky lights its black wall.

## Material Table and Synchronisation Gotchas (M14.4)

- **A draw with the material set is `unsafe`** (`IndirectDraws::draw`).
  The array's slots look empty to vulkano, so its checked draws refuse the set.
  What is ours to keep: whoever submits such a draw keeps the `MaterialTable`
  until the GPU is done (the packet does), and an index comes from the store
  in the same frame as the table: when a material leaves, those that came after
  it get other indices (M16.5).
- **4,096 textures is the limit** (`MAX_TEXTURES`), checked against the device
  at start. A material whose textures no longer fit keeps its factors, gets the
  fallback's textures and is named in an error: in the editor's Console, or on
  stderr.
- **A draw still costs vulkano a look at every slot,** written or not: about
  0.2 ns for each, so 1 ms for 1,000 draws at the limit. The scene is one call
  for each block and view; keep it that way.
- **A file is matched by `asset_source::content_key`,** never by the text of a
  path: the watcher, an entity and a material each spell it their own way.
- **A render pass that states one external dependency loses the implicit one**
  for that direction. One written only for the textures left the attachments'
  first transition waiting for nothing. State what the attachments need, too.
- **`cargo xtask smoke` checks synchronisation** (since M14.5): the validation
  layer names a command that does not wait for the one whose result it uses.
  lavapipe runs one thing after another, so nothing else here would notice; a
  real GPU shows it, and not reliably. Three things the check does not see:
  textures in the material table's array, what only happens between two frames
  of a headless run (each waits for the one before), and passes that none of
  the three runs draws.
- **vulkano 0.35 does not see that a shader reads an image whose sampler has a
  binding of its own.** It takes the sampler for what is read, so its barrier
  before the draw lets the shader see nothing new. A pass that samples such
  images states the dependency itself, as `crusty-gui`'s `ui_render_pass` does:
  WGSL has no other form. In GLSL, use `sampler2D`.
- **Nor does it see a `texelFetch`.** An image that a shader reads in that way
  alone gets no barrier for the read. Take one sample of it at least: with a
  nearest sampler, `textureLod` at the middle of a texel gives the same value.
- **vulkano 0.35 presents without a semaphore** behind anything but the bare
  acquire. `gpu_context::Presents` gives it one, and keeps it until the same
  image is presented again.

## GPU Culling Gotchas (M14.5)

- **A new view is one more `CullView`** (`cull_views` in `deferred_renderer.rs`):
  a frustum, and whether skinned meshes always count. Its pass binds
  `IndirectDraws::visible(view)` and calls `draw(builder, view)`.
- **The order of the draws is part of the picture.** Two surfaces at the same
  depth go to the one drawn first. A place in `visible` comes from the mesh's
  index and the instance's rank, never from which thread was first: no
  `atomicAdd` that hands out places.
- **`draw_indexed_indirect_count` has no checks,** neither vulkano's nor the
  driver's. The buffers have room for every instance in every view, and each
  frame in flight has its own (`SlotBuffers`).
- **`gl_InstanceIndex` is a place in `visible`,** not an instance. A new
  shader that draws the scene checks bit 31 of that entry. Clear means a ring instance.
  Set means a prop in the low 30 bits. Bit 30 says its page has no history.
- **A page comes back with `PropArena::show`,** without another read or upload. Only the
  render thread knows which pages the last frame drew. Reloading even the same world needs
  another arena. Keep each kind's material wanted and get its index after `MaterialStore::update`:
  an index stored with the page could name another material next frame.
- **An object that vanishes at the edge of the screen has wrong bounds.** The
  GPU tests `GpuMesh::aabb_min` and `aabb_max`, turned into the world by the
  instance's matrix.

## Velocity Gotchas (M14.6)

- **A camera that jumps needs `GameWorld::camera_cut()`:** a teleport, a respawn, a
  cut in a cutscene. Without it the target holds a jump of half the screen as
  motion. Another camera entity and new contents are cuts by themselves.
  A respawn of the own player does not cut yet.
- **`InstanceData::last` counts in the frame before's region**
  (`SkinnedPaletteFrame::last`), which can be in another buffer. Only the
  geometry pass has it bound.
- **Whatever keeps a region longer needs more regions.** A frame that reads the
  region of two frames ago makes it 6, and one more gate in `begin_frame`.
- **Where depth is 0 the velocity is 0,** also while the camera turns. Whoever
  reads the target rebuilds that motion from the camera.
- **Do not test a velocity for exactly 0.** It is the difference of two
  projections, and a driver may round one of them differently.
- **A particle takes the fog, and the sun's colour if it is `lit`.** The fog only takes its
  light: particles are added to the picture, which has the fog's own colour already. Fire
  shines by itself, so `lit` is off unless somebody sets it. No shadow falls on a particle.
- **Particles, the grid and debug lines write no velocity.**
- **The grid, debug lines and outline have no jitter, and the scene's depth has.** They are
  drawn over the finished picture, without a depth attachment, with
  `frame.still_clip_from_relative`. What the scene hides of them they ask `scene_depth.glsl`.
  While there is a jitter, or the scene has fewer pixels, it is bound to a depth of its own,
  drawn without either (`still_depth_pass.rs`): the meshes once more, only for frames that
  draw something over them. No depth that is made up from the jittered texels will do, as at
  the edge of a surface the texel is of one side in one frame and of the other in the next. A
  new pass over the picture reads the same set.

## Anti-aliasing Gotchas (M16.14)

- **Every rule that keeps ghosts away also takes something thin away.** A wire of half a pixel
  is missed by half of the frames, and the 3 x 3 pixels of those have nothing of it. When the
  mean was held to them alone, the wire kept a tenth of its light, and the similarity of the
  whole picture was still 0.99. So after a change to `resolve.frag` look at `wires_smooth`
  beside `wires_supersampled`, and run the tests in `deferred_renderer/tests/resolve.rs`: they
  measure a wire's light, what a wire and a cube leave behind, and how much a still picture
  flickers.
- **What a new pass draws needs a velocity, or a word in the picture's alpha.** Without either
  the mean takes it for something that stands still: a line a pixel wide that moves is nearly
  gone. Particles write how bright they are into the alpha, and the mean counts less there.
- **What reads the scene's depth or velocity after the scene gets them with the jitter.** The
  resolved picture has none.
- **A pass has to say which of the two sizes it means** (M16.15): `render_size` is that of the
  scene and its depth, `output_size` that of the picture. Below 100% they differ, by a ratio
  that is not quite the same in x and y, since both are rounded. What is drawn over the picture
  reads a depth of the output size (`still_depth_pass.rs`).
- **A pixel at 67% sees a texel near it in fewer frames,** so what is kept for a number of
  frames has to be kept for longer. With the wire's memory as at 100% a thin wire had 62 to 75%
  of its light, and with it by the share of texels 76 to 94%.
- **Captures without `anti_aliasing: true` run with `--no-anti-aliasing`,** so that a golden of
  another pass does not change with the resolve. With it a picture depends on the frames
  before it: give the scenario at least 32.

## Local Server Gotchas (M12.5)

- **Run it.** `cargo xtask host` starts SpacetimeDB on 127.0.0.1:3100 unless it
  is running, publishes the module and ends; `--stop` stops it, `--port` runs
  another beside it, `--wipe` deletes the world first. It prints the command to
  join and the one that shows the log. The data is in `.spacetime/<port>` in
  the checkout; removing a worktree removes it.
- **A server has no collision until it is given some** (M17.1), and until then it lets
  nobody in: the client prints `EntryRefused`. `host`, `server-gate` and `publish.ps1` give it
  some after the publish. After a `spacetime publish` by hand:
  `cargo xtask fill-world --server <address or name> --module <name>`, with `--zones` for a world
  of many, once all of its databases are published. It needs the login that published them. `publish.ps1`
  publishes a world of one zone and refuses one of many.
- **A server has no abilities either until it is given them** (M18.7), by the same commands and with
  the collision. `cargo xtask publish-data [--module <name>] [--zones]` gives a running server only those of
  `content/data/abilities.table`, while people play: the one of `host`, or with `--server` one elsewhere. An ability without
  a row is taken away, and the command says so. Publish to Server in the table editor runs that command for the server and
  the module of the Play settings, if that server is on this computer.
- **The numbers of an ability come from its row.** `combat::ABILITIES` only says which there are and what each
  does; a client asks `SpacetimeNetClient::abilities`. The server asks for the row in each step, so between two steps of a cast it may be another
  one, or gone. What has to stay as it was goes into a row of its own, like the start and end of a cooldown.
- **A world of four zones:** `cargo xtask host --zones --module <name>` (M17.2). Each zone of
  `content/world/greybox.world.ron` is a database: zone 0, where players start, has the name of the world,
  the others `<world>-<number>`. The program `fill_world` reads that manifest, and the server gets
  the zones with the collision (`use_world`). Take another name than `rust-engine-dev`, where you have a
  world of one zone: a world may only grow. Before it publishes, `host` refuses to turn one zone into four,
  to drop a zone and to take a cell from one. `cargo xtask zones-check` tries this on a server of its own.
- **Playing in another zone than the first:** walk there. A login that begins in zone 0 is led to the zone that
  has its player. A test calls `dev_teleport`, or `SpacetimeNetClient::dev_go`, which tries
  until the player is there. Both reach a neighbour and no zone beyond it. `--connect <address> <world>-2 --world <world>` works only for a player who is already there.
- **In the client, key by who and not by number** (`game_shared::net::protocol`): `ActorId` for a player or an NPC,
  `ActorRef` for one life of them, `NetId` for a row. Two zones give out the same `entity_id`s, and a player gets another one
  in each. A cast takes a `Target`, made by `EntityState::as_target` or `Target::of_row`.
- **`--wipe` deletes a world as a whole,** all databases that it has, also zones that the new one will not have. It
  refuses a database that belongs to another world (`w-1` may be zone 1 of `w`). A wipe that was interrupted
  leaves a world that `host` refuses until you wipe again. By hand (`spacetime delete`) take the
  start zone last: it lists the others, and a database that is published again under the old name also has the old
  identity, so a mix of old and new zones is not noticed by the server.
- **A zone has only its cells and those around them.** Beyond that is no ground, and a wall a metre before it
  (`game_shared::border`). Nothing holds an NPC or a `dev_teleport`. To get a fallen player back, damage them until they die
  (`spacetime call --server http://127.0.0.1:3100 <database> dev_damage <entity_id> 10000.0`): they come
  back at the zone's spawn point.
- **NPCs walk at the height of the zone's spawn point,** so it needs flat ground for 10 m around
  (`ZONE_SPAWN_POINTS` in `greybox_gen`), and has to be 20.5 m from other zones.
- **New collision takes effect at once,** without a publish. A game client that has other
  collision leaves then, so give players the new build first.
- **A module from before M17.1 cannot follow a newer one** in the same database. SpacetimeDB refuses
  to remove a table that has rows, so it needs another name or `--wipe`.
- **Name the server in every `spacetime` command** (`--server
  http://127.0.0.1:3100`). The CLI's default may be Maincloud, which is public.
- **Everything local hosts with it:** `scripts/host_local.ps1`, the editor's
  "Host a Game", and the target Server of Build Game when its address is this
  machine. `server/publish.ps1` is for a server elsewhere.
- **Its server accepts no login of another one.** A `spacetime` command with
  your normal login gets a 401. An editor layout saved before this may still
  name port 3000: that starts a second server there, or fails if one of yours
  is on it. Set the port to 3100 in the play settings.
- **A client keeps one login per world and server** (`credentials_key` in
  `game_client_net`), and a world has the name of its first database. All zones of a world get the same
  one (`set_world`). It is written only when it is new: a client that reads the file while another one
  writes it finds it empty and is a new player. A server on this machine counts by its port, one elsewhere by its
  address and port. The same server under another name or IP counts as another
  one, and the client is a new player there. `--net-id <name>` keeps a separate
  login. Until CRU-135 all servers elsewhere shared one file,
  `rust-engine-<module>` (`rust-engine-<module>-<name>` with a `--net-id`). To get
  that player back, join once, then replace the new file in
  `~/.spacetimedb_client_credentials/` with the old one, under the new one's name.
  Two clients with one login put each other out of the world, the editor
  included: give a second one a `--net-id`. When a server refuses a login, the
  client takes a new one and is a new player there. So two checkouts that take
  turns on one port lose each other's players: give one of them another `--port`.
- **On Windows a child inherits handles you never see.** cargo passes its own
  output on beside the copies xtask uses, so a server that is to stay must get
  none of them (`detach` in `spacetime.rs`), or whoever reads the output waits
  for ever. The server's own `spacetime.pid` is locked while it runs.
- **Check xtask for Windows from Linux:** `rustup target add
  x86_64-pc-windows-msvc`, then `cargo clippy -p xtask --all-targets --target
  x86_64-pc-windows-msvc`. It needs no linker.
- **A protocol bump leaves every old database behind.** `init` does not run
  again, so the database keeps its old number and all new clients refuse it.
  Publish under a new name, or wipe it and lose its players.
- **The bindings follow the module.** After a change to a table or a reducer:
  `spacetime generate --lang rust --module-path server/game_module --out-dir
  game_client_net/src/module_bindings`. After a change to `admit_player`, `ask_transfer` or `report_to_neighbour`,
  also those with which the module calls another copy of itself:
  `spacetime generate --bindings module --lang rust --module-path server/game_module --out-dir server/game_module/src/neighbour`.
  The module only compiles with the old ones in place, so change the reducer, generate, and then change its callers.
- **To upgrade SpacetimeDB:** first stop every server that `host` started, with
  `cargo xtask host --stop`: a running one stays on its old version. Set the `=`
  version in `server/game_module`, both modules of `server/idc_check` and `game_client_net`.
  Run `cargo update -p spacetimedb --precise <version>` in the first three and
  `-p spacetimedb-sdk` in the root. Install that CLI, regenerate the bindings,
  and run `cargo xtask idc-check` and the live tests in
  `game_client_net/tests/acceptance.rs`. An xtask test finds a missed version.
  A database on disk goes along (tried from 2.16.3 to 2.19.0, players kept), but not back: the older
  server refuses it from then on. Copy `.spacetime/<port>` of the stopped server first if you may
  want to return.
- **The client library's automatic reconnect stays off:** nobody calls `with_automatic_reconnect` (new in 2.18).
  After a lost connection our client starts from nothing, with a new `enter_world`.
- **`spacetime start --in-memory` still writes database names to disk.** A
  throwaway server needs `--data-dir` and `--config-path` too, or the next one
  refuses the same names with a 403.
- **Removing or changing a column needs `--wipe`, or a migration in the module.** By
  itself SpacetimeDB cannot carry the old rows over and refuses the publish. Since 2.19 the
  module can bring code that does (`spacetime migrate generate`, by its release notes); we have
  not used it yet.
- **`held_intent` is the list of players online**, one row each, dead ones
  included. Loops about players go through it: `player` keeps everybody who ever
  played.
- **`move_tick` does not step a player at rest**: grounded, no velocity, nothing
  queued or held. Code that moves a player or the ground under one must say so:
  set `grounded` to false, give a velocity, or reset the row with
  `stop_and_settle`, which allows a second to settle. New collision wakes nobody:
  clients leave when it changes, and settle when they come back.

## Replication Cost Gotchas (M13.3)

- **A transaction that changes a public row sends a message to every client that
  sees the row**, however small the change. In a crowd of 250 that is 250
  messages. What happens per input must not touch a public row that others
  subscribe to; what happens per tick belongs in one transaction, `move_tick`.
- **An update carries the old and the new row in full.** So a player is three
  rows, by who needs it and how often: `player` (rarely changes), `player_pos`
  (34 bytes, 20 times a second, for everybody near) and `own_player` (exact
  motion state, ack, mana, for its owner). A new field goes into the one whose
  readers need it, and never into `player_pos` without a look at hotspot-250.
- **The simulation runs on `own_player`, never on `player_pos`**, which is
  rounded to 1/1024 m. `write_motion` writes both.
- **`own_player` is not secret.** Clients subscribe to their own row, but could
  ask for another. Nothing private goes in there.
- **Join a player's rows inside the row callbacks**, where the client's cache
  shows exactly the state of that transaction. Joined at the end of a frame, a
  position from before a respawn gets the new life.
- **The client turns off two defaults of the SDK.** Compression is done anew for
  each client and message, and costs a busy area more time than all the rest.
  "Confirmed reads" hold each update back until it is on the server's disk.
  Without them a client may have seen the last moment before a server crash,
  which is then lost; it gets the kept state when it connects again.

## Server Gate Gotchas (M13.1)

- **`cargo xtask server-gate` measures the server.** Without the name of a scenario it begins with `cargo xtask verify --server`,
  and stops if that fails. Each scenario gets a new
  server on port 3190 with a new database and 2,000 offline players, 60 s to
  warm up, and one window of 10 minutes. `--minutes 1 uniform-250` is a quick look,
  `hotspot-150` another crowd, `--offline 0` a database without old players,
  `--runs 3 --soak` the whole gate. The numbers also go to
  `<target>/server-gate/report.json`, and the server's and the bots' files of
  the last run stay beside it in `run/`.
- **Build nothing beside it**, in no other checkout or session either: a
  compiler makes the ticks three to five times slower. A run is **void**, and
  says nothing about the server, when other programs used more than half a core
  in some minute or the bots sent more than 1% of their inputs late.
- **"inputs of all bots" falls when the server lets players in slowly** or
  drops them: a bot has inputs due only while it is alive in the world. Below
  90% (churn 75%, because it is away part of the time) the run fails, since the
  server had less to do than the scenario says.
- **One thread plays five bots.** 50 bots on one thread could not read what a
  crowd of 250 sends, and that looks like a slow server. For the same reason
  they take no world events (`SpacetimeNetClient::without_world_events`) and read the
  client's tables.
- **A server that cannot send as fast as it must keeps the rest in memory**,
  without limit: about 13 GiB a minute with 250 players in one place. The
  command stops a run at 16 GiB, prints what it has and fails it. Round trips
  read "nothing measured" there, because no ping comes back in 2 s.
- **The tick time is a line in the module's log** (`Timing span "move_tick"`),
  and ticks per second are its lines counted: SpacetimeDB skips a tick it is
  late for. `move_tick` writes none while nobody is online, so an idle
  server's log does not grow.
- **"Predictions corrected" compares the client with the server.** The bots run
  the game's own prediction (`game_client_net::prediction`), one step per input.
  A state from the server that is more than 1 cm off counts, and "corrected by"
  is how far the newest predicted position jumped. "Moves without an input" are
  the usual reason: the input came after its tick, so the server repeated the
  last one, and at 4 m/s that is a jump of 0.2 m. When the server lags by more
  than 2 s, as in a hotspot it cannot serve, both read about 100%.
- **Ticks that get slower over a long run can come from the bots.** Look at where
  they stand before looking for a leak: when half of them were stuck on slopes, a
  tick took 9 ms instead of 6, because a blocked step costs twice as much.
- **To split a tick into our code and the database**, profile the server
  (`sudo perf record -g -p <pid>`) and take the samples of the thread `wasm-…`. Fold
  their times over the tick's 50 ms and keep the densest 6 ms: that is the tick, the
  rest is mostly the players' input calls. Our code is the frames in
  `perf-<pid>.map`; libc shows as `[unknown]` as well, so go by the file.
- **`seed_offline_players` works for the database's owner only** and adds
  players that nobody can log in as. Use it on throwaway databases.

## Zone Link Gotchas (M17.3)

- **`DbConnection::build()` blocks until the socket is open, and has no limit.** Only the own zone is opened on the game's
  thread, as before. A neighbour has one attempt at a time: nothing can stop one that never ends, and more would pile up.
- **The SDK makes a runtime for each connection, unless it is called inside one.** `Link::open` enters the shared one.
  To drop a connection does not close it then: `Link` calls `disconnect` and ticks once more.
- **A call leaves with the next `poll`.** Two clients in one test both have to be polled, or one waits for a call that the other never sent.
- **Subscriptions are answered one by one.** Rows of two of them are never there together the first time, also when one step of the server wrote
  them. `abilities()` waits for its own subscription and not only for `config`.
- **Each link has to read its own pings** (`Link::clock_samples`). One that does not has no clock, and without a clock everybody stands at their newest
  position: they jump from step to step, and a test that compares positions at rest sees nothing wrong.
- **The first ping goes before the cells are asked for,** as its answer would wait behind their rows. `NetClock` also begins anew
  if a later round trip takes less than half as long.
- **`ping_result` is one row for each login,** so two clients of one login would read each other's. The client takes the answer of
  its own call (`ping_then`). The row stays for older clients.
- **From a zone's spawn point other neighbours are open than from where a test wants to be.** To test what is opened, go there, leave, and log in again.
- **A login is stored for each server address,** port included. Through a proxy one is somebody else.
- **The greybox's camera stands still** at (−24, 0, 14) and looks along +X. For a picture of players put them in front of it.
- **`seam-250` and `seams-500` of `server-gate` are not part of the gate,** and are run by name. The first has everybody in sight of everybody, over one
  border; in the second the bots walk along four borders, so that links open and close, and cross them.

## Handoff Gotchas (M17.4)

- **`cargo xtask handoff-check` is the test of faults,** about 7 minutes on a server of its own. `--kills 2` is a look. It fails
  if its faults did not hit both a call that had not run and a result that was not back: then it proved nothing.
- **Fifty players cross in one tick** if a closed border holds them first: `set_player_limit` 0 in the next zone, let them walk, then 250. All
  stand at the same wall then. The change takes up to a second, until the next report.
- **A player in transit is not in `held_intent`.** So a loop over those online leaves them out by itself. Code that finds a player another way
  (`dev_damage`, a target by number) has to ask `handoff::in_transit`.
- **While a result is under way the player is in both zones,** once with a session or an `arrival` and once frozen. Look for the row with more `handoffs`, and never
  for the only one.
- **The result of a call comes even if its reducer fails, and then it is gone.** To hold a handoff open in a test, call `dev_fail_results(true)` in the old zone as the owner: it
  asks again each second and never learns the answer, until you turn it off.
- **Nobody is handed over before their client has said to which zones it is connected** (`connected_to`). A test that calls reducers by itself meets a closed border.
- **After a handoff that was rolled back the player is where they were before the step over the border,** not where they stood when they were let go.
- **An empty private table more leaves the clients connected, and to take it away disconnects them.** So one Cargo feature (`another_build`) makes both kinds of publish, as often as
  one likes. A column more can only be had once.
- **`spacetime sql` starts a program and takes some 50 ms.** To look at something that lasts that long, ask over HTTP (`Asker` in `xtask::spacetime`).

## Crossing Gotchas (M17.5)

- **The two zones' changes come over two connections, in any order.** For a moment there are two rows of a player who crosses, or none. Take people
  from the snapshot, where `Sight` has chosen, and never from the rows of a `Link`.
- **Times of two zones must not be compared or mixed.** Whatever keeps samples of somebody starts anew when their row is another zone's.
- **Code that predicts has to call `set_walls` after each `poll`,** before it handles the events. Without walls it runs through a closed border and is
  corrected with every answer.
- **A border that closes while somebody is in the strip before it costs up to 1 m once:** the server lets those past the wall walk on to the line, and the client
  learns of it later.
- **The far row of a player who stopped is written again** if it names another cell, within two seconds, and at once when they log out. It is written at most once a
  second while they walk, so it could name the cell before for good.
- **For delay use `slow_way` in `game_client_net/tests/common`,** a TCP relay, and not `tc netem`: that needs root and slows the whole machine.
- **The client tests of a zone's limit restore it in a drop guard** (`Alone` in `crossing.rs`). One that fails would otherwise leave a full zone behind, and all after it fail too.
- **A zone knows of no connection of a player who just came,** and closes its borders to them. So `take_over` brings the list that `connected_to` brings otherwise,
  or whoever runs on around a corner hits a wall that their client does not see.
- **Measure how far a prediction was off with `AckCheck::off()`.** If an input comes late, the server makes a step without one. That answer is for no open input, so there
  is no `error`: the way from it to the newest state was 1.8 m with a server 450 ms away, of which the player sees 0.2 m.

## Gotchas of Fighting over a Border (M17.6)

- **After a change of `attacks_from_neighbour` or of what it takes, generate the module's own bindings again,** as for the other calls between zones. They
  need a module that compiles: take `outbox(…)` and `#[target]` from `attack_outbox`, generate into `server/game_module/src/neighbour`, and put them back.
  A change of `Attack` itself needs no new bindings, but a higher `ATTACK`.
- **Code that hits somebody goes through `hits::hit`** if another zone may have the attack too, and through `targets::damage_entity` only if none can.
- **Who can be hit is in `live_targets`:** who is played, and who has arrived but whose client has not taken over. Whoever is in transit is not in it.
- **Live tests of borders run on a server in memory** (`zones-check` has one beside the one that it kills). With other programs at the disk the server waited
  for it for over a second: no zone hears of another then, all borders close, and attacks are dropped, as they should.
- **To see attacks come late, call `dev_hold_attacks(true)` as the owner** in the zone that sends them. They all go when it is off.
- **To put an NPC near a border, call `dev_teleport_npc` as the owner.** All of them live farther from one than any ability reaches.
- **A player who is put at 1 m beyond a border stays in their zone,** because of the 4 m of play. Put them farther in first, and let them walk.
- **`projectile.at_micros` is by the clock of the zone that launched it,** and the client reads it by the clock of the zone that has the row. With all zones on one host that is
  the same. With several hosts it is off by the difference of their clocks, as is the 1 s after which an attack is dropped.
- **Bolts drop,** with 20 m/s² and not 10. One that is aimed at somebody hits them; one that somebody steps into has to be thought through in a test.
- **Nobody walks more than 17 m outside their zone** (`border::OUTSIDE_M`, a wall in `Place::hold`), also where the border is open. Whom a Nova can reach and the largest range count on it.
- **The range of an ability is refused above 47 m** by `check-tables` and by the server.
- **`fight-100` of `server-gate` is not part of the gate,** and is run by name. It gives the abilities a tenth of their damage, or a Nova among 100
  people would leave nobody standing. Its bots step from side to side, since a client that stands still sends no input and the load would be less than it looks. They stand to cast a Firebolt: a step ends a cast.

## Inter-database Call Gotchas (M17)

A module can call a reducer of another database (`spacetimedb::outbox!`, `#[reducer(on_result(..))]`).
Tried on 2026-12-28 with SpacetimeDB 2.16.3 and 2.19.0 and two small databases on the agent server,
their data on disk, or taken from [its documentation](https://spacetimedb.com/docs/databases/inter-database-communication):

- **A call between databases runs exactly once,** also over a crash. In trials with
  `kill -9` none was lost or doubled. Calls through one outbox to one database stay in
  order, and so do their results.
  Alone, a call arrives after 5 ms and its result is back after 11 ms, on both versions; in
  some runs, also on both, it was three times that.
  2.19.0 has up to 16 under way at once: the last of 50 queued together arrives after 0.06 s,
  and about 870 arrive a second. On 2.16.3, with one at a time, it was 0.6 s and 80.
- **The reducer that gets the result runs once,** and hears only success or an error. If it
  fails, its changes are lost, the call is deleted all the same, and nothing runs it again.
- **A call cannot be taken back.** While its target does not answer it waits, for ever if
  need be, and those behind it as well.
- **After a start of the server a database sleeps until somebody contacts it,** and its
  calls wait with it.
- **Publishing a changed module:** with a reducer added the connections stayed, and calls were
  held up for 32 ms at most on 2.16.3; on 2.19.0 once for 35 and once for 112 ms. With a
  column added it took 0.6 s, disconnected the clients of that database only and kept the rows.
  The database itself stays open; only a start of the server reads it from disk.
- Databases can call each other only on one server or cluster.
- A module can call a copy of itself: tried with one module in two databases.
- One login is the same identity in every database of a server. The receiver of a call
  sees the calling database's identity as the sender. Anybody may call the same reducer.
- `client_connected` also runs for a database that calls, with that database as the sender. If it
  refuses, the call is tried again for ever. The game's module has none since M17.2: `enter_world` makes
  the account.

## Import Gotchas (M16.2)

- **A name of a mesh or a clip is not always a file.** `models/Duck.glb` is the mesh
  that its import makes and `Defeated.fbx#Walk` a clip of it. Read both with
  `assets::import::read`, never with `asset_source::read_bytes`, and split a clip's
  name with `import::split_clip`.
- **`IMPORT` in `assets/import/rule.rs` has a version.** Raise it with every change
  of what an import gives: a reader, the settings or the format. Without that, a cache
  keeps the old result on every computer but a fresh one, such as CI's. A test with
  the hashes of two meshes fails when you forget.
- **A client from a checkout needs `--features asset-disk`**, or its models are an
  error that says so. A build of the whole workspace has it on.
- **A model has no pictures.** They are read once, when a source is added, for the PNG files
  beside its `.material` files. Another picture beside a glTF changes neither its mesh nor those.
- **A material slot belongs to a part of the mesh by its place in the list.** A source
  whose parts changed places needs its slots set again.
- **The editor does not try a mesh again that it could not load** until a file or the
  list of assets changes: an import takes too long to fail in every frame.
- **Who keeps something that was read from a model** forgets it when the source changes,
  or it shows the old one: a world in `animation::reload::invalidate_models`, a panel of the
  editor in `App::use_imports`.

## Packaged Game Gotchas (M16.1)

- **A test from the repository proves nothing about a package.** The game looks for
  `game.pak` and then for `content/`, beside the program and in the current
  folder. Start it in an empty folder, as `cargo xtask verify --packaged` does.
- **A `game.pak` left beside `target/debug/game` is read by every run** of that
  build, tests included. `cargo xtask` refuses to run the game beside one.
- **A build of the whole workspace has the feature `asset-disk` on for the game.**
  Only `cargo clippy -p game_client` shows that a loader asks for the folder.
- **Read a content file with `content_format::read`, not with `ron`.** In a pak it is binary. A new
  kind of file needs `impl Content` and a line in `converter` (`crates/cook/src/binary.rs`),
  where a test fails for RON in `content/` that it does not know.
- **Both forms must read the same.** Tests compare them for every file in `content/` (there) and
  for random values of every component (`engine/tests/component_files.rs`).
- **Ask `exists` before you read a file that may be missing.** A headless run from a
  pak fails for every file that was read and is not there.
- **Tests pass `AssetFiles::in_folder(..)`.** The game's own source is set once for
  the whole process, and the first test to set it wins.

## Performance Gotchas

### Profile Before Optimizing

```rust
crate::profile_function!();
crate::profile_scope!("expensive_operation");
```

### Avoid Per-Frame Allocations

```rust
// BAD: Allocates every frame
fn update(&mut self, world: &World) {
    let entities: Vec<Entity> = world.query::<&Transform>()
        .iter()
        .map(|(e, _)| e)
        .collect();
}

// GOOD: Reuse buffer
struct MySystem {
    entity_buffer: Vec<Entity>,
}

fn update(&mut self, world: &World) {
    self.entity_buffer.clear();
    self.entity_buffer.extend(
        world.query::<&Transform>().iter().map(|(e, _)| e)
    );
}
```

### Batch Rendering

```rust
// BAD: Draw call per entity
for entity in entities {
    draw(entity);
}

// GOOD: put every instance in the frame's list. The GPU culls it and draws all
// that shares a vertex and index block with one call (`3d/gpu_cull.rs`).
draws.add(owner, mesh_index, mesh, instance);
```

## Common Errors and Fixes

### "Entity does not exist"

```rust
// Entity was despawned but reference kept
// FIX: Check existence before access
if world.contains(entity) {
    world.get::<&Transform>(entity)?;
}
```

### Transform Scale is Zero

```rust
// Scale components clamped to prevent matrix singularity
transform.scale.x = transform.scale.x.max(0.001);
```

### Gizmo in Wrong Position

```rust
// Probably using local transform instead of world transform
// FIX: Use hierarchy::get_world_transform()
let world_pos = hierarchy::get_world_transform(world, entity);
```

### Mesh Renders at Origin

```rust
// Model matrix not applied
// FIX: Check push constants include model matrix
push_constants.model = world_transform;
```

### Physics Body Doesn't Move

```rust
// Check body type - Static bodies never move
// FIX: Use Dynamic for movable bodies
RigidBodyType::Dynamic
```

## Testing Patterns

### Unit Tests for Systems

```rust
#[test]
fn test_damage_system() {
    let mut world = World::new();
    let entity = world.spawn((Health { current: 100.0, max: 100.0 }, Damage { amount: 10.0 }));

    damage_system(&world, 1.0);

    let health = world.get::<&Health>(entity).unwrap();
    assert_eq!(health.current, 90.0);
}
```

### Tests Of Loaded Models

A test that loads a model gets the game's axes: glTF's `(x, y, z)` arrives as
`(-z, x, y)`.

## Debugging Tips

### Visual Debugging

```rust
// Draw debug lines (add to debug render pass)
debug_draw.line(start, end, color);
debug_draw.sphere(center, radius, color);
debug_draw.aabb(min, max, color);
```

### Console Commands

```
stat fps          # Show FPS overlay
entity.count      # Count entities in world
help              # List all commands
```

### Profiler Shortcuts

- **puffin**: Built-in, shows flame graph
- **Tracy**: External, more detailed timeline

## Code Style

### Error Handling

```rust
// Use Result for recoverable errors
pub fn load_asset(path: &Path) -> Result<Asset, AssetError> {
    let file = std::fs::read(path)?;
    // ...
}

// Use expect() only for programmer errors
let value = map.get(&key).expect("Key should exist after insert");
```

### Naming Conventions

| Type | Convention | Example |
|------|------------|---------|
| Components | PascalCase noun | `Transform`, `MeshRenderer` |
| Systems | snake_case verb | `update_transforms`, `apply_damage` |
| Resources | PascalCase noun | `Time`, `EditorState` |
| Events | PascalCase past tense | `EntitySpawned`, `CollisionOccurred` |

### Module Organization

```rust
// mod.rs exports public API
pub mod components;
pub mod systems;

pub use components::*;
pub use systems::{TransformSystem, PhysicsSystem};
```

## Patched Dependencies

These crates are forked in `crates/` directory:

| Crate | Reason | Issue |
|-------|--------|-------|
| `vulkano-shaders` | No GLSL compiler, so no `shaderc` and no CMake | CRU-101 |
| `emath` | DragValue crash fix | egui #7747 |
| `transform-gizmo` | Z-up coordinate system | Custom |
| `transform-gizmo-egui` | Z-up coordinate system | Custom |

When updating egui, check if patches are still needed.
