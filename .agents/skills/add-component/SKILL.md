---
name: add-component
description: Add or change an ECS component end to end — the struct with its description, the registry, the Inspector section and Add Component entry, old scene files, tests. Use when a task introduces or extends a component.
---

A component is described once, with `#[derive(Schema)]`. Scene files, prefabs,
copy and paste, undo of a delete and Play all follow from that: there is no
code of its own for any of them. Exemplar: `OrbitCamera` in
`game_shared/src/components.rs`.

## Steps

1. **Define** it as plain data with `#[derive(Debug, Clone, Schema)]` and
   `Default`, which holds what a new one has. Engine components:
   `engine/src/engine/ecs/components.rs` or the module they belong to. Gameplay
   components shared with the server: `game_shared/src/components.rs` (must
   stay engine-free; it is wasm32-checked). No methods with behaviour — logic
   goes in a system. The marks on fields and types are listed at the top of
   `crates/schema_macros/src/lib.rs`. Those you will need:
   - Doc comments are the help text in the editor. Write them for a user.
   - `entity` on a reference to another object, `asset = "mesh"` on a path. The
     first gives a copy the new id; without it the copy still points at the
     original.
   - `transient` on runtime state: it never reaches a file, and Play and Stop
     reset it.
   - `color`, `degrees`, `radians`, `unit`, `range`, `group` for the editor. A
     range is a limit for edits only: clamp where the value is **used**, since a
     file can hold anything.
2. **Register** it with one line: `register` in `engine/src/engine/ecs/registry.rs`,
   `register` in `game_shared/src/components.rs`, or `EnginePlugin::components`
   for a plugin, which is asked also when it is off. The order there is the order
   in files, so add yours at the end of its list.
3. **Inspector** (until M18.3 draws it from the description):
   `engine/src/engine/editor/inspector_crusty.rs` needs an `edit_*` section
   called from `render_components`, which removes it by its key, and an entry in
   `render_add_component`. Drawing a row must not write to the component
   (KNOWLEDGE.md ▸ Component Schema Gotchas). Inspector edits do **not** record
   undo yet, so do not claim it.
4. **Content.** Re-save scenes that should carry it in the editor.

## Changing one that is in files already

- A renamed field: `was("old")`. One that is gone: `gone("old")` on the type.
- A new field: what a file means that leaves it out is the default, or
  `missing = …` where older files meant something else.
- Any other old form: `upgrade = fn(&mut Node)` on the type.
- What does not fit is kept as the file has it and never an error, so a mistake
  here is silent: write the test for the old file first.

## Tests

- Nothing to add for files, copy, delete with undo, Play and Stop: they are
  tested with random values for every component of the engine and of
  `game_shared` (`engine/tests/component_files.rs`, `scene_edits.rs`). So is
  that the Inspector changes nothing by drawing it (`inspector_crusty.rs`). One
  of a plugin takes the same way; `schema::sample::Dice` makes values of it for
  a test of its own.
- `component_files.txt` holds what the code before M18.2 wrote. It stays as it
  is, and a new component does not go there.
- A changed one: each old spelling, `upgrade` and `fits` with a file that has it
  (`MORE` in `component_files.rs`), and what clamps a value where it is used.

Done when `cargo test` passes and the Inspector adds, edits and removes it.
