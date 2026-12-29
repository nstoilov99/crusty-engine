# ADR 0008 — One description of the data: components, prefab links, tables

**Status:** proposed (2026-12-29) with the plan of M18.

## Context

M18 wants an editor that is driven by data it can describe. Today every component is written out by hand:

- in five lists: the types of the scene file, saving, loading, the spawn of a prefab, and the Inspector (22 sections, 18
  entries in Add Component). They already disagree: a particle effect in a prefab is dropped when a graph spawns it.
- in 73 places that write to the world. Three places record undo.
- A scene with a component that the program does not know does not load at all.
- A prefab is one entity without children, and an instance does not know where it came from.
- The numbers of the abilities are constants in `game_shared`, so a new cooldown needs a new server module.
- Claw (M21) needs field descriptions as well, for `[Edit]` and for the components that Rust offers to scripts.

## Decision

**The schema**

1. **One description for each type,** made by a derive macro of our own from the Rust struct: a key for the type and for each
   field, former keys, kind, unit, range, group, flags, and the doc comment as help text. Defaults come from `Default`.
   It lives in `crates/schema`, which knows neither the engine nor hecs and builds for wasm32, so `game_shared`, the server
   module, the graph crates and Claw can use it.
2. **A description is data and can be made while the program runs,** because a script's fields are known only then and
   change with each reload. Whoever draws or saves fields never asks whether a Rust type is behind them.
3. **A value is a plain tree** (numbers, text, lists, named fields). The scene file, copy and paste, undo, prefabs, tables
   and the cook all carry this one form.
4. **The engine has a registry of components:** for each the key, the description, and functions to read, write, insert and
   remove it, and to do what else a change needs (physics bodies, transforms). `game_shared` and plugins hand in theirs. A component
   stays registered when its plugin is off, so its data survives.
5. **What the program does not know, it keeps.** An unknown component or field stays in the entity as a value, is shown as
   unknown, and is written back unchanged. A file of a newer version is refused, not half read.
6. **The scene file keeps its form:** the same names and tags. Only what is new gets new words.

**Undo**

7. **A command names entities by id** and holds values before and after. An edit, an added and a removed component are one kind of
   command. One that finds nothing to change says so.

**Prefabs**

8. **The scene stores a link and what differs,** not a copy: the prefab's path, the changed fields, added and removed components
   and entities. A prefab is a tree of entities, and one inside another is a link again. A variant is a prefab whose root is a link.
9. **Differences are found when the scene is saved,** by comparing the instance with its prefab, and are not recorded at each
   edit. So no way of editing can forget to record. The price: a value set by hand to exactly what the prefab has is no difference,
   and follows the prefab later. Godot does the same.
10. **Each entity of an instance has a computed id,** from the id of the instance and its own id in the prefab, and so on
    inwards. It is the same at every load, so references into an instance hold.
11. **One function turns links into plain entities,** from data to data, without a world. Loading, spawning from a graph, the
    collision cook and the package all call it. In the package scenes and prefabs are already plain.
12. **When a prefab changes, open instances are compared with the old prefab and built from the new one.**
    A difference whose target is gone is kept, shown as unused, and removed only by the user.

**Tables**

13. **A table is a RON file with rows of one Rust struct,** described by the same derive. Each row has a key that never changes.
    A data asset is a table with exactly one row.
14. **Abilities get a typed table in the database,** filled by an owner-only reducer in one transaction, with a hash over
    the values. What an ability does stays code, its numbers are data. There is no general way to publish any table until
    a second one needs it.
15. **The server decides by the row that it has at that moment.** A cast that is under way ends by the new numbers. A
    cooldown that runs keeps its end.

## Consequences

- M16.3 turns scenes into MessagePack and M18.2 changes the types behind them. Whichever lands second adapts; the test
  "each component is the same after RON → binary → value" belongs to both.
- The collision cook reads prefabs too, and names them as inputs, or a changed prefab would leave client and
  server with different collision.
- A prefab is named by its path, like every asset. Moving one breaks the links until the editor can move assets.
- Adding a component is: derive, register, done. The `add-component` skill shrinks to that.
- Zones (M17) get the same numbers one after the other. For some seconds two may differ. Each hit is decided by
  one zone, so nothing contradicts itself.

## Alternatives considered

- **`bevy_reflect`:** 13 direct dependencies, another version of glam, and we would still write the registry, the editor's
  rules and the bridge to Claw. **`facet`:** small, but the same work remains, and it is young.
- **Only serde:** it can read and write fields, but knows no ranges, units, groups or help, and cannot list them.
- **Recording an override at each edit,** as Unity does: every way of editing (gizmo, graph values, reparenting, plugins) has
  to do it, and one that forgets loses work without a sign.
- **Names instead of ids as keys,** as Godot did until 4.6: a renamed child loses its overrides.
- **A copy in the scene beside the link:** the game would load it faster, but two truths drift apart. The cook gives the same speed.
- **Tables as one block of bytes in the database,** as collision is: less code for each table, but ADR 0003 settled on
  rows, and a client could not subscribe to a part.
