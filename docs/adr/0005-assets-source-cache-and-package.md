# ADR 0005 — Assets: source in Git, imports in a cache, binary in the game

**Status:** accepted by the owner (2026-12). Built in M16 (`docs/roadmap/ROADMAP.md`);
until then the engine works as described under Context.

## Context

The editor saves scenes, materials, graphs and other small assets as RON
(ADR-006, "RON for Scene Serialization", in `docs/DECISIONS.md`). An imported
model becomes a binary `.mesh` and `.anim` in `content/`, and Git keeps those.
The source file (`.fbx`, `.glb`) stays where it was, and the `.mesh.ron` file
beside the mesh records a path that breaks on another computer.

An export packs all of `content/` as it is. The packaged game therefore parses
RON, carries source files, and even loads the `.glb` instead of the `.mesh`.

Unity and Godot keep the source file in the project, the imported result in a
hidden cache, and convert text to binary for the game. Unreal saves binary
files that cannot be merged and only remembers where the source was.

## Decision

1. **In Git: what people make.** RON stays the format that the editor saves. The
   source file of a model lives in `content/`, with a file beside it that holds
   the import settings and every edit made by hand: the material slots, and the
   animation markers that are inside the `.anim` today. It replaces the
   `.mesh.ron` beside the mesh and saves no path to the source.
2. **In a cache: what an import produces.** The cache is outside `content/`,
   Git ignores it, and deleting it is always safe. A result is made again when
   its source, its import settings or the importer changes.
3. **In the game: only what it uses, in binary.** The cook converts all RON
   content (scenes, prefabs, materials, graphs, animation graphs, blend spaces,
   curves, input assets). The pak holds no source file and no file that the
   game does not use.
4. **What a file is for decides what it is, not its folder.**
   - *Content* is made for the game by the editor or a tool. It is cooked.
   - A *player setting* is written by the player's game. It is never in a pak and
     belongs in a folder of the user.
   - *Deployment config* (`net_config.ron`) belongs to whoever ships or hosts the
     game. It stays text beside the executable.
   - The editor's own files (layout, preferences) never ship.
5. **A `.mesh` or `.anim` without a source stays a valid asset** and stays in
   Git, such as a mesh that a tool makes.

## Alternatives

- **Binary files in the editor, as in Unreal.** Changes could not be read or
  merged, and agents could not edit them.
- **RON in the packaged game.** Works today: the largest scene, 89 KB, parses in
  about 1 ms. It gets worse with large scenes and with cells that load while
  the player moves.
- **Imported files in Git.** A fresh checkout works at once, but Git keeps every
  version of every large result, and source and result can disagree.
- **Source files outside `content/`.** Not needed once the pak holds only used
  files, and harder to find.

## Consequences

- A fresh checkout has no cache. The editor, the tests, `cargo xtask`, the
  collision cooker and the export need one shared step that imports what is
  missing, also without a window.
- An import has to give the same bytes on Linux and Windows, because collision
  is cooked from meshes.
- The game reads three things through `.mesh.ron` today, and each needs a new
  place before that file goes: the material slots
  (`game_client/src/asset_resolve.rs`), and the axis correction for old `.mesh`
  and for old `.anim` files (`was_converted_twice` in
  `engine/src/engine/assets/mesh_import.rs`). The slots go into the cooked
  mesh. The correction goes: nothing in `content/` needs it (see the last
  section).
- Every runtime loader has to read from the pak and accept the binary form.
- Key bindings have to become content. Today the defaults are in code
  (`default_action_set`), the editor saves changes to `config/input_actions.ron`
  in the working directory, and an export leaves that file out. The
  `.inputaction` and `.mappingcontext` files in `content/` are read only by the
  editor. One file replaces both (see the last section).

## Changed when it was built

- **The material slots do not go into the cooked mesh** but stay in the `.import` file, of which the pak has the
  materials alone (M16.2). In the mesh, another material would have made its cooked collision out of date.

## Settled by the plan of M16

- **The binary format** is MessagePack with field names, written from the same serde types, behind a header with
  the kind and version. Compact formats such as postcard cannot read the scene format: it has internally tagged enums and
  `ron::Value`. They would need a second schema for each type.
- **The file beside the source** is `<source>.import`, for example `Duck.glb.import`. The cache is `.cache/import/` in
  the project folder. A scene names the source file; a clip goes by its name in it
  (`Defeated.fbx#Walk`).
- **Key bindings** become one content file, `content/input/default.input`. It replaces `config/input_actions.ron` and
  the `.inputaction` and `.mappingcontext` files.
- **`was_converted_twice`** is removed, not applied once: no `.mesh.ron` in `content/` records `ZUp`, so no mesh or clip there
  takes the correction (checked 2026-12-29).
- **Git LFS** is the owner's decision once the sources pass 200 MB together or one passes 50 MB.
