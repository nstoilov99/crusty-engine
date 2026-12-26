# ADR 0004 — Claw, the engine's own scripting language

**Status:** accepted by the owner (2026-12) for the prototype, M21.1. The full
language (M21.2 onwards) starts after M18.2 and only if the prototype's
results hold (`docs/CLAW.md` ▸ Results).

## Context

Gameplay is written in Rust or as a script graph. A Rust edit rebuilds in 3 to
11 s on the build server, but it also restarts the editor and loses the
running game, and it asks everybody on the team to know Rust. The graph
interpreter needs neither, but it is slow for anything heavy and hard to read
once it grows. The owner wants code that reads like C#, runs close to Rust,
changes while the game runs, and works together with graphs, plugins and Rust.

## Decision

This is the whole language as intended. What exists today: `docs/CLAW.md`.

1. **A language of our own: Claw** (Component Language for Actors and Worlds),
   in `.claw` files. The syntax is a subset of C#'s; the model is Verse's: a
   script is a component on an entity, with `Start` and `Update`.
2. **Claw is translated to Rust and compiled by `rustc`.** The target is
   within 3% of the same code written in Rust. The game loads the result as a
   library; the server module compiles it in.
3. **No garbage collector and no visible borrow checker.** Values are copied,
   entities are handles that are safe to keep, lists and strings free
   themselves. The one word to learn is `ref`, on an argument that a function
   changes.
4. **No `null`.** What may be missing is `Entity?` and has to be checked
   before use.
5. **An error stops only the script that made it,** and says which file and
   line. A script that does not compile leaves the version before it running.
6. **Saving a script changes the running game** and keeps its values: fields
   are matched by name and type, new ones take their default.
7. **`[Client]`, `[Server]`, `[Shared]` say where code runs,** as realms do in
   graphs. Server scripts work out abilities, quests, NPCs and loot, and ask
   for the result with commands. Rust checks and applies every change that
   counts, and keeps login, movement checks and saving to itself, as ADR 0003,
   decision 11, says. What a client script writes, `Position` for one, changes
   the local scene only. A server change goes live by publishing the module,
   not by hot reload.
8. **Marks expose script code to the rest of the engine:** `[Node]` makes a
   function a graph node, `[Edit]` puts a field in the Inspector. More follow
   as they are needed.
9. **Scripts talk by direct call** (`door.Open()`) **and by event**
   (`Send(DoorOpened)`). Graphs can do both.
10. **Rust offers components and functions to scripts with a mark on the Rust
    side,** through the component schema of M18.2 and not a second list. The
    engine's basics are always there. A game's own functions need one line at
    the top of the file (`using Combat;`), so that two modules may use the
    same name and a reader can see where a function comes from. The VS Code
    extension adds that line.
11. **Existing graphs keep working.** Later they compile through the same path
    and get the same speed. Text and graphs are not converted into each other.
12. **Waiting is part of the language:** `await Seconds(2)`.
13. **Scripts get no file or network access** unless it is granted, so that
    player mods stay possible.
14. **Tools:** errors in the editor, script fields in the Inspector and a VS
    Code extension with completion come first, a debugger later. Scripts can
    be edited in a tab of the engine's editor or in an external program; the
    user chooses.

## Consequences

- Everybody who writes scripts needs the pinned Rust toolchain. Players do
  not have it, so mods need another way to run Claw, not decided yet.
- Exported games need the scripts compiled in, which the prototype does not do.
- Libraries are never unloaded, because a script's text may still be in use.
  Each save in a session costs the size of one small library.
- Rust's error messages must never reach a script author. Whatever Claw's
  checker accepts has to build; a `rustc` error is a bug in `crates/claw`.
- Two unrelated projects use the name: a small language for WebAssembly
  components (`esoterra/claw-lang`), and one for Scratch that also uses
  `.claw` files (`BD103/Claw`). Accepted for an engine's internal language.

## Alternatives considered

- **C# through .NET:** the syntax, a debugger and editor support for free,
  but garbage collection pauses, a runtime to ship, and no code shared with
  the SpacetimeDB module.
- **Lua,** listed in the roadmap until now: easy to embed, far from Rust's
  speed, and no types to build Inspector fields and graph nodes from.
- **Hot-patching Rust** (Subsecond): solves the restart, but not a changed
  struct, and nothing becomes easier to write.
- **A compiler of our own** down to machine code (Cranelift, LLVM): no Rust
  toolchain needed, but slower code (Cranelift) or a very large dependency
  (LLVM), and a second path for the server. Mun and Roto show it can be done.
  It is the likely answer for mods.
