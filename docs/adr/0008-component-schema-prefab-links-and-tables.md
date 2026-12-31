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
   field, former keys, kind, unit, range, group, flags, and the doc comment as help text. It also keeps the Rust path, names and types,
   so that Claw can write Rust that reads a field directly (ADR 0004, point 10). Offsets hold for one build only, so the registry of the running program gives them, not the description. The set of flags is open: M21 adds those for scripts and mods.
   A former key is a name; any other old form has one function beside the description, run on the value before it is read, which knows the form by its keys. So a component needs no version of its own; the file has one.
   It lives in `crates/schema`, which knows neither the engine nor hecs and builds for wasm32, so `game_shared`, the server
   module, the graph crates and Claw can use it.
2. **A description is data and can be made while the program runs.** Such fields are not a component of their own, since hecs cannot
   hold one. Their values are a map by field name inside the component that names the script or the graph, and only what differs from the
   default is saved. Graph variables are the first user (M18.3), `[Edit]` fields of scripts the second (M21).
   Several scripts on an entity are one component with a map by script, each with its values, so an override on one leaves the others alone.
3. **A value is a tree of a type of our own.** It remembers the names of choices, the width and sign of whole numbers, and `f32` by its bits (RON knows one NaN, so every NaN becomes that one).
   `ron::Value` does none of that: read and written back, `Linear` becomes `()`.
   One kind of leaf is the source text of what this build does not know; it is compared and hashed as text. The scene file, copy and paste, undo, prefabs, tables and the cook all carry this one form.
   Graph documents keep `PinType` and `PropValue`: those belong to pins and to files that exist, and know pins that are no values. One module converts a graph's variables into a description, and values both ways.
4. **The engine has a registry of components:** for each the key, the description, and functions to read, write, insert and
   remove it, and to do what else a change needs (physics bodies, transforms). `game_shared` and plugins hand in theirs. A plugin describes its
   components also when it is off, so their data survives. An entity has at most one component of a key.
5. **What the program does not know, it keeps, in such a leaf:** an unknown component, and an unknown field of a known one or of the file around it. It is shown as
   unknown and written back unchanged, as is a value that this build cannot hold, such as a choice that it does not know. The package leaves it out and says so.
   Reading corrects nothing: what is saved, compared and undone is what the file says, and a limit applies where the value is used. A file of a newer version is refused, not half read.
6. **The scene file keeps its form:** the same names and tags. Only what is new gets new words. What a file leaves out
   means what it meant to the reader that wrote it, which is not always the default of a new component: a body without
   `linear_damping` has 0, a new one 0.05. The description holds both.

**Undo**

7. **A command names entities by id, and a field by its path,** and holds that field's value before and after, not the whole component. An edit, an added and a removed
   component are one kind of command. It works on the scene's document (entities, order of roots, folders, terrain), and says whether it changed something.

**Prefabs**

8. **The scene stores a link and what differs,** not a copy: changed fields, added and removed components and entities. A prefab is
   a tree of entities, and one inside another is a link again. A variant is a prefab whose root is a link. One override is one field, through named fields and the
   keys of a map; a removed entry is an override too. A graph's value goes by name and kind, also when it is removed. A list is one value, as is a choice when the instance chose another case.
   The case belongs to the path: the radius of a capsule is not the radius of a ball.
9. **Overrides are found by comparing;** no edit has to report one. So no way of editing can forget to record: a forgotten record loses work without a sign, while a write that
   goes around the commands, and past the lint, becomes an override at the next save, which Details shows and one click removes. An instance is compared with the prefab **as it was when the instance was built**, which the scene's document
   holds in memory, with all links resolved, and no file holds. So a change deep inside is no override of the instances outside. At loading that is the prefab's file as it is then. Saving never reads a prefab's file. One function does it for saving, Details, copy, Play and rebuilding.
10. **An override begins when a value is made different from the prefab's. It ends by Revert, by setting the prefab's value, or when the prefab is saved after Apply, never because
    the prefab changed by itself.** So each instance keeps the list of its overrides. Only two things change it. The function of decision 9 compares: after a command
    the fields that the command names, and all of them before a save and before a rebuild, adding what is new. And undo and redo put back what the command noted: whether each field that it names
    had an override before and after. Whatever was not named stays, also when the prefab now has the same value. Revert is a command too, also when no value changes.
    Apply marks an override as waiting, in the open document only; the prefab's save ends it when both have the applied value, by a command in the scene's history ("Applied to barrel.prefab"), so undo, redo and "unsaved" need no rule of their own. When the editor saves a prefab, the instances in open documents are rebuilt first, and then that command runs. It keeps the redo steps.
11. **Each entity of an instance has a computed id,** from the id of the instance and its own id in the prefab. The root has the id of the instance.
    That holds through a variant, whose root is a link itself: the entities of its base are computed from the same id, and `at` names no step for that link.
    An instance inside has the id computed for it, and its entities are computed from that one, so after Unlink every id is what it was. An id is the same at every load and in the package, so references into an instance hold. An id in a file, also one in the value of an override, is as that file sees it: a scene names the lamp of an instance by its computed id, and a copy of the instance gets the copy's.
    The id in the prefab's file is the prefab's own; it is mapped for each instance before comparing, and back by Apply.
12. **One function, `resolve_links`, turns links into plain entities,** from data to data, without a world. Loading, spawning from a graph, the
    collision cook and the game from a package all call it. A package keeps the links: they are read by the same code as in the editor, so ids, plugins and what cannot be applied
    are the same in both. Its build resolves every scene and prefab once and stops at a mistake. (Until M18.4 this said that they are plain in the package. A prefab that a graph
    spawns had other ids then, because the ids of its parts need the path to them.)
13. **An instance is built from the prefab's saved file.** When that changes, all of the instance is first compared with the old prefab, then built from the new one with its overrides, in every open document, prefab tabs too, also when the changed prefab is deep inside. A scene that plays does so after Stop.
    A closed scene does so when it is opened. What a command holds of an instance, it holds as a file would: link and overrides, and a field that had no override as "the prefab's own". So undo gives the prefab's value of today.
    A command on a part that the prefab no longer has changes the override that was kept, so undo goes on past it.
14. **An instance whose prefab is missing is not compared:** its overrides are written back as they were read. So nothing on it can be edited but what is its own (name, parent, place, position, rotation), its list of overrides, and entities added to it. **An override whose target is gone is kept,** shown as unused, and removed only by the user. An added entity whose parent is gone stands under the instance's root, marked, and is written back with its old parent.
    The other way round: a component that the instance added and the prefab now has too stays the instance's, as a whole. What the instance removed stays removed, with all below it, also if the prefab loses it and gets it back.

What an action means on a part of an instance, seen from the link that is edited (the root of an instance inside another is a part of the outer one):

| Action | Meaning |
|---|---|
| Change, add or remove a component; rename a part | an override |
| Delete a part | an override: removed |
| Add an entity under a part | an entity of the scene, no override. It stands after the prefab's own children |
| Move a part to another parent or place in the order | refused, with the reason and Unlink as the way out |
| Duplicate or copy a part | a plain entity, added; an inner instance stays one |
| Duplicate or copy the root | another instance with the same overrides, and copies of the entities added to it |
| Name, parent, place in the list, position and rotation of the root | belong to the instance, no override. Scale is one |
| Unlink | plain entities, one level, with the ids that they had. An instance inside stays one and takes over the overrides of the outer one on its parts; of two for the same target, that of the outer one stays. Unused overrides are named before they go |
| Anything that changes an override, Unlink too, while the prefab is missing | refused, with the reason. Revert works. Undo and redo are not refused: they change the list of overrides, as for a part that is gone (decision 13) |

In the file:

```ron
(
    name: "Barrel 2",
    guid: Some("5f0c…"),                   // the instance
    prefab: "prefabs/barrel.prefab",
    parent: (parent_name: "Yard", parent_guid: Some("77…")),  // its own, too
    position: (4.0, 0.0, 0.0),             // its own, no override
    rotation: (0.0, 0.0, 0.0, 1.0),
    overrides: [
        Set(at: [], path: [Component("Transform"), Field("scale")], value: (2.0, 2.0, 2.0)),            // the root
        Set(at: ["a1…"], path: [Component("PointLight"), Field("intensity")], value: 40.0),             // the lamp of the barrel
        Set(at: ["b7…", "a1…"], path: [Component("Collider"), Field("shape"), Case("Capsule"), Field("radius")], value: 3.0),  // in a prefab inside it
        Remove(at: ["c3…"], path: []),                                                                  // an entity
        Remove(at: ["a1…"], path: [Component("AudioEmitter")]),
        Set(at: ["a1…"], path: [Name], value: "Red Lamp"),
        Set(at: ["d4…"], path: [Component("GraphRunner"), Field("values"), Key("speed"), Case("Float")], value: (type: "Float", value: 2.0)),
        Add(at: ["a1…"], path: [Component("ParticleEffect")], value: (…)),                              // added entities are entities of the scene
    ],
)
```

`at` goes from the outer prefab to the inner one. `path` has the steps `Name`, `Component`, `Field`, `Case` and `Key`, the same type that commands use, so it can be read and shown also when the prefab or the component is unknown. A file with two entries for one target is refused.
An entry of a map whose values are of several kinds names its kind (`Case` after `Key`): when the prefab has another kind there later, the override is unused and does not put a number where an object is.
An added entity names the instance that it is in, beside its parent: `parent_instance: Some("5f0c…")`. An id alone does not say whose part it was once the part is gone (decision 13).

**Tables**

15. **A table is a RON file with rows of one Rust struct,** described by the same derive, with flat fields. Each row has a key that never changes.
    A data asset is a file of a type that allows exactly one row.
    A table is stricter than a scene: a field that is missing is a mistake unless its description says what that means,
    and the limits of the description are checks. The editor shows a table with its mistakes; the game, the cook and the publisher take only one without any.
16. **Abilities get a typed table in the database,** filled by an owner-only reducer in one transaction, with a hash over
    the values. What an ability does stays code, its numbers are data. It is the only table that M18 publishes; there is no general way before a second one needs it.
17. **The server decides by the row that it has at that moment.** A cast that is under way ends by the new numbers. A
    cooldown that runs keeps its start and end. An attack that crosses into another zone carries the numbers of the zone it came from, as they were at the crossing.
    A bolt in the air reads its damage when it hits, unless it has crossed. When the row is gone by then, nothing happens.
    What type of ability an id is, is fixed in code and never changes.

## Consequences

- M16.2 rewrites paths in scenes and M16.3 turns them into MessagePack. M18.2 changes the types behind them, and M18.4 adds paths inside
  overrides. The one that lands second adapts, in its own PR.
- The collision cook reads prefabs too, and names them as inputs, or a changed prefab would leave client and
  server with different collision.
- An instance with one changed material slot no longer follows the prefab's other slots, because a list is one value.
- A prefab is named by its path, like every asset. A moved one leaves its instances marked; the link can be set to the new path and all overrides are back.
- A reference inside an unknown component of a prefab cannot be mapped for each instance.
- Adding a component is: derive, register, done. The `add-component` skill shrinks to that.
- M19 can use the same comparing for its saves.
- Zones (M17) get the same numbers one after the other. Until all have them, two may differ. Each attack has one set of numbers, so nothing contradicts itself.

## Alternatives considered

- **`bevy_reflect`:** 13 direct dependencies, another version of glam, and we would still write the registry, the editor's
  rules and the bridge to Claw. **`facet`:** small, but the same work remains, and it is young.
- **Only serde:** it can read and write fields, but knows no ranges, units, groups or help, and cannot list them.
- **Recording an override at each edit,** as Unity does: 73 places write to the scene today, and every new one (plugins, Claw) would have
  to take part. A command names an entity and a field, and need not know that prefabs exist. Unreal and Godot compare as well.
- **Dropping an override once the prefab has the same value,** as Unreal does: what the user set on purpose would vanish because somebody changed the prefab,
  and nothing would say so (the owner's decision, 2026-12-29).
- **Names instead of ids as keys,** as Godot did until 4.6: a renamed child loses its overrides.
- **A copy in the scene beside the link:** two truths drift apart, and it saves little: to copy the parts of a prefab that is read once costs less than to read each of them from the file.
- **Tables as one block of bytes in the database,** as collision is: less code for each table, but ADR 0003 settled on
  rows, and a client could not subscribe to a part.
