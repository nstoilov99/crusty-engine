# Claw

The engine's scripting language, `.claw` files. **This is a prototype**
(M21.1), behind the Cargo feature `claw`, which is off by default. Why it is
the way it is: [ADR 0004](adr/0004-claw-scripting-language.md). What comes
next: `docs/roadmap/ROADMAP.md` ▸ M21.

## Try it

```bash
cargo run -p game_client --features editor,claw
```

Open `scenes/claw_door.scene`, press Play, walk to the door, then change
`content/scripts/Door.claw` and save. To attach a script yourself: Add
Component ▸ Claw Script, then its path under `content/`.

## What works today

```csharp
component Door {
    [Edit] public float Speed = 2.0;   // marked for the Inspector, not shown there yet
    Entity? player;                    // may be missing, so it must be checked
    bool locked = false;

    void Start() { player = FindEntity("Player"); }

    void Update(float dt) {
        if (!locked && player is Entity p && Distance(p) < 3.0)
            Position.Z += Speed * dt;
    }

    [Node] public void Lock(bool shut) { locked = shut; }   // a graph node
}

[Shared] float Half(float x) { return x / 2; }              // game and server
```

- **Types:** `float`, `int`, `bool`, `Vec3`, `Entity`, `Entity?`, and text in
  `Print` and `Fail`.
- **Statements:** `if`, `while`, `for`, `break`, `continue`, `return`, `var`.
- **From the engine:** `Position`, `Self`, `FindEntity`, `PositionOf`,
  `Distance`, `Print`, `Fail`, and the usual maths (`Min`, `Clamp`, `Sqrt`…).
- **Marks:** `[Edit]`, `[Node]`, `[Client]`, `[Server]`, `[Shared]`.

One file holds one component, an entity carries one script.
`crates/claw/tests/everything.claw` uses all of it.

## How it works

| Step | Where |
|---|---|
| Text → checked program → Rust source | `crates/claw` (`claw::compile`), no dependencies |
| Rust source → library | `rustc`, started by the worker in `engine/src/engine/scripting/claw.rs`; results are kept in `.claw-cache/`, which is safe to delete |
| What host and script agree on | `crates/claw/src/rt_host.rs`, `#[repr(C)]`; raise `ABI_VERSION` with every change |
| Running, reloading, errors | `ClawScriptSystem`, in Update after the graph runner and before the camera |
| Script functions in graphs | `script_nodes` in `engine/src/engine/plugins/graph_scripting.rs`; a graph emits `Effect::CallScript` |
| `[Shared]` and `[Server]` functions | `server/game_module/build.rs` writes them into the module, if that is built with its own `claw` feature |

A worker thread looks at `content/scripts` every 30 ms. A script that
compiles replaces the one before it between two frames. A field that still
has its old default takes the new one; every other field keeps its value.

## Results

What the prototype had to prove, on 2026-12-26. Windows is GitHub's hosted
runner; the owner's desktop has not been measured yet.

| Point | Result |
|---|---|
| Saved to running in under 0.5 s, values kept | ✅ 0.11 s on Linux; 0.39 s on Windows, 0.44 s at worst of 28 |
| Within 3% of Rust | ⚠️ `Orbit`, all maths: 1 to 2% slower. ❌ `Door`: 8 to 11%; `Drift`, three lines: 2 to 9% |
| A graph node | ✅ `claw.Door.Lock`, called from a graph |
| A mistake shows its line and does not crash | ✅ and the version before it keeps running |
| One function shared with the server | ✅ same bits for four inputs in a local database, a wrong value refused |

In absolute terms the gap is 0.5 ns per entity and frame on Linux and 2 ns on
the Windows runner: with 20,000 doors, 0.01 to 0.04 ms a frame. It is the cost
of handing an entity to a script, so it shows only where the script itself
does next to nothing.

Repeat it with
`cargo run --release -p rust_engine --features claw --example claw_bench`, on a
machine that does nothing else. The server comparison is by hand: build the
module with `--features claw`, publish it to a local database and call
`check_claw_door <seconds> <speed> <what the game got>`.

## Limits of the prototype

- An endless loop or endless recursion in a script hangs or crashes the
  editor.
- A new `[Node]` function appears in graphs after a restart.
- Not in the language yet: `ref`, structs, lists, `await`, events, calls from
  one script to another, `using`.
- Scripts run in the scene the editor started with, not in a second tab
  (M18.1), and not in an exported game.
- Two scripts whose components have the same name get the same graph nodes,
  and the last one wins.
- `FindEntity` can find an entity that has no Transform. It is not `none`, but
  `is Entity` says no, because there is no position to give.
- `Sin` and `Cos` may differ in the last bit between game and server. The rest
  of the maths is the same on both.
- `.claw-cache` grows by about 0.4 MB with every saved version.
- CI does not build the `claw` features. The tests are
  `cargo test -p claw` (part of the workspace run) and
  `cargo test -p rust_engine --features claw --test claw`.
