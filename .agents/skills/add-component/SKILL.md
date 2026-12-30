---
name: add-component
description: Add or change an ECS component end to end — the struct with its description, the registry, what the Inspector shows, old scene files, tests. Use when a task introduces or extends a component.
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
   - Doc comments are the help text in the editor, on F1 and in the tooltips. Write them
     for a user: what it does, not how. The unit, the limits and the default are shown
     beside it. A test in `game_client/src/plugin.rs` finds a component, a field or a
     case without one; what only a programmer needs goes in a `//` comment.
   - A reference to another object is a `Uuid`, or a `String` with `entity`: a
     copy then gets the new id. Without the mark a `String` still points at the
     original. `asset = "mesh"` on a path.
   - A struct or enum that a field has needs `#[derive(Schema)]` as well.
   - `transient` on runtime state: it never reaches a file, and Play and Stop
     reset it. The Inspector shows it while the game runs, so give it a `label` and
     a `unit`, too, or `flags("hidden")`.
   - `color`, `degrees`, `radians`, `unit`, `range`, `group` for the editor. A
     range is a limit for edits only: clamp where the value is **used**, since a
     file can hold anything.
2. **Register** it with one line: `register` in `engine/src/engine/ecs/registry.rs`,
   `register` in `game_shared/src/components.rs`, or `EnginePlugin::components`
   for a plugin, which is asked also when it is off. The order there is the order
   in files, so add yours at the end of its list. The program stops at the start
   if the type has the key of another one, or `Parent`, is an enum, or has a
   field called `type`.
3. **Inspector.** There is nothing to do: its section, its rows, undo and the entry
   in Add Component come from the description. Look at it in the editor, and set
   `group` on the type (where Add Component lists it), `unit`, `range` and `group`
   on the fields. `label` is for a key that does not say what it is, `at_most` for
   the lower one of two numbers, and `flags("hidden")` takes a row away. Only what a description cannot say
   goes to `engine/src/engine/editor/component_looks.rs`: a note, a row that has no
   effect now, a field that takes another along, a component that cannot be with
   another one.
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
  that the Inspector changes nothing by drawing it, and adds, edits and removes it
  with undo (`inspector_crusty.rs`). One
  of a plugin takes the same way; `schema::sample::Dice` makes values of it for
  a test of its own.
- A field of a Rust type that no component had yet: add it to `read_as` in
  `engine/src/engine/ecs/registry.rs`, or `every_field_is_where_the_registry_says`
  stops with its id.
- A changed one: add each old spelling, and a file for `upgrade` and `fits`, at
  the **end** of `MORE` in `component_files.rs`, and test what clamps a value
  where it is used. `component_files.txt` holds what the code before M18.2 wrote
  and never changes. What is different goes to `component_files_changes.txt`, also
  for a new field: run
  `WRITE_COMPONENT_FILES=1 cargo test -p rust_engine --test component_files`
  and read the diff of that file.

Done when `cargo test` passes and its section in the Inspector reads well.
