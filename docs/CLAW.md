# Claw

The engine's scripting language, `.claw` files. **This is a prototype**
(M21.1), behind the Cargo feature `claw`, which is off by default. Why it is
the way it is: [ADR 0004](adr/0004-claw-scripting-language.md). What comes
next: `docs/roadmap/ROADMAP.md` ▸ M21.

## Try it

```bash
cargo run -p game_client --features editor,claw
```

Scripts run only in the scene the editor starts with, not in one opened in a
tab (M18.1). So once: set Project Settings ▸ Editor startup scene to
`scenes/claw_door.scene`, save and restart. Then press Play, walk to the door,
change `Speed` in `content/scripts/Door.claw` and save.

To attach a script yourself, put the file under `content/scripts/`, then Add
Component ▸ Claw Script, and type its path as `scripts/Door.claw`.

To lock the door from a graph, add a Graph Runner to it with
`graphs/claw_lock.graph`. For a graph of your own:

- A new graph is Shared, and scripts belong to the client. The editor cannot
  change that yet: copy `claw_lock.graph`, or write `realm: Client,` in the
  file.
- The nodes are under Scripts, `Door: Lock`. With nothing wired to **Entity**,
  the call goes to the entity the graph is on.
- A `[Node]` function returns nothing and takes `int`, `float`, `bool` and
  `Vec3`.
- After changing a function's name or parameters, restart the editor. A graph
  that still has a value for the old parameter says so and does not run.
- Graphs run before scripts, and a call arrives after that frame's `Update`:
  a door locked at Begin Play still moves for one frame.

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
`crates/claw/tests/everything.claw` uses all of it, but only to test the
compiler: it is not for running.

### Coming from Unity

| Unity | Claw |
|---|---|
| `class Door : MonoBehaviour` | `component Door` |
| `void Update()` and `Time.deltaTime` | `void Update(float dt)` |
| `transform.position.y += 1;` | `Position.Z += 1;` (Z is up) |
| `new Vector3(1, 2, 3)` | `Vec3(1, 2, 3)` |
| `Debug.Log("n: " + n)` | `Print($"n: {n}")` |
| `Mathf.Sqrt(x)` | `Sqrt(x)` |
| `GameObject.Find("Player")` | `FindEntity("Player")`, an `Entity?` |
| `if (player != null)` | `if (player is Entity p)` |
| `[SerializeField]` | `[Edit]` |
| `switch`, `foreach`, `const`, `private` | not there; the error says what to write |

## How it works

| Step | Where |
|---|---|
| Text → checked program → Rust source | `crates/claw` (`claw::compile`), no dependencies |
| Rust source → library | `rustc`, started by the worker in `engine/src/engine/scripting/claw.rs`; results are kept in `.claw-cache/`, which is safe to delete |
| What host and script agree on | `crates/claw/src/rt_host.rs`, `#[repr(C)]`; raise `ABI_VERSION` with every change |
| Running, reloading, errors | `ClawScriptSystem`, in Update after the graph runner and before the camera |
| Script functions in graphs | `script_nodes` in `engine/src/engine/plugins/graph_scripting.rs`; a graph emits `Effect::CallScript` |
| `[Shared]` and `[Server]` functions | `server/game_module/build.rs` writes them into the module, if that is built with its own `claw` feature; `scripts/Door.claw` becomes `claw_Door` there |

### Eight at a time

A script that calculates a lot runs for eight entities at once, with the
vector instructions every x86-64 processor has. Nobody has to ask for it, and
the results are the same to the last bit, but for one mistake of `rustc`
([Limits](#limits-of-the-prototype), 0.0 divided by 0).

- `crates/claw/src/blocks.rs` writes `Update` a second time, on the types in
  `rt_blocks.rs`. The loop over single entities stays, and runs whatever does
  not fit: the last few, new ones, entities whose fields do not lie in a row.
- An `if` runs both its sides, and each entity keeps what is meant for it. A
  loop needs the same number of turns for all eight.
- When the eight do not stay together, or one of them fails or prints, the
  block is dropped and they run one by one. A block works on copies, so nothing
  has happened yet. The same goes for a lot of work behind an `if` that only one
  or two of them take. If blocks keep being dropped or have little to do, they
  are hardly tried any more.
- Not in a block: `Self` and everything about other entities, text, functions
  that call themselves. If `Update` always does one of those, has too little to
  calculate, or is longer than about 35 full lines, there is no second version.
  Of the scripts below only `Orbit` has one.
- `cargo test -p claw` compares both ways on made-up worlds, with failures,
  stopped rows and rows of other scripts in between.
- So every operator and built-in function exists twice. Who changes one in
  `check.rs` changes its twin in `blocks.rs` too, and uses it in
  `crates/claw/tests/blocks/mix.claw`, or nothing compares them.
- AVX2, vectors twice as wide, is not used. On the desktop it would take 6% off
  `Orbit`, and 16 to 23% off small scripts of one or two nanoseconds; one with
  much `Min` and `Max` took 46% less, another 3% more. An exported game would
  have to carry both versions and pick one at the start. To be looked at again
  when scripts ship with games (M21, task 5).

This is also why some maths is not Rust's (`rt_core.rs`, `rt_helpers.rs`). Of
0.0 and -0.0 its `min` and `max` may give either one. Its `sin` and `cos` are
those of the system, or of `rustc` for a number it knows, and differ in the last
bit. Claw's are as exact, and the same on every system and on the server. From
100,000,000 on, where an `f32` skips whole turns, an angle counts as 0.

A worker thread looks at `content/scripts` every 30 ms. A script that
compiles replaces the one before it between two frames. A field that still
has its old default takes the new one; every other field keeps its value.

## Results

What the prototype had to prove, on 2026-12-26 to 29. The measure is the
owner's Windows desktop (Ryzen 9 9950X3D). The build server runs Linux on a
Ryzen 7 9700X; the runners are GitHub's hosted Windows machines.

| Point | Result |
|---|---|
| Saved to a moved door in under 0.5 s, values kept | ✅ 0.21 to 0.22 s, 0.25 s at worst of 56 |
| Within 3% of Rust | ✅ table below |
| A graph node | ✅ `claw.Door.Lock`, called from a graph |
| A mistake shows its line and does not crash | ✅ and the version before it keeps running |
| One function shared with the server | ✅ same bits for four inputs in a local database, a wrong value refused |

ns per entity and frame, 20,000 entities, the whole system with recording who
moved, best of 400 turns, the range of three quiet runs, four on the
desktop. The last column compares the two within each run:

| Script | Machine | Rust | Claw | |
|---|---|---|---|---|
| `Drift`, three lines | desktop | 1.04 to 1.08 | 0.76 to 0.78 | 27 to 30% less |
| | server | 1.23 to 1.24 | 0.89 to 0.91 | 27 to 28% less |
| `Orbit`, all maths | desktop | 306.2 to 306.3 | 42.1 to 42.2 | 86% less |
| | server | 315.9 to 316.1 | 46.5 | 85% less |
| `Door` | desktop | 1.71 to 1.74 | 1.50 to 1.57 | 8 to 13% less |
| | server | 2.26 to 2.28 | 1.60 to 1.64 | 28 to 30% less |

This does not make Claw faster than Rust. The generated loop is Rust too, only
written in a way nobody would by hand. `Orbit` runs eight at a time; one after
the other it takes as long as in Rust. In the other two, one test
tells everything about a row, and the moved rows are handed over in one piece. A
Rust system that did the same would be as fast. How the compiler lays out so
small a loop moves either side by 10% and more, and the desktop, the server and
GitHub's machines do not agree on it: a version that was 16% faster than Rust on
the server was 13% slower on the desktop. So a change here is measured on the
desktop.

What made the difference there was writing down who moved. The command buffer
now keeps those in a list of their own, 8 bytes each, which Rust systems use as
well.

Until 2026-12-27 `Door` took more than twice as long as this Rust version and
`Drift` 3.5 times. Most of that was not in the scripts: the runner compared the
path of every script with the loaded one every frame, 3.4 ns each, and the
benchmark did not time that. A `ClawScript` now says when it changed
(`ClawScript::set`), and only then are all of them looked at; a despawned one
counts as a change. One that moves from entity to entity between two frames does
not, and is noticed within 64 frames. The rest was in the generated loop, which looked up the player
twice per door in a table in memory, tested three things per row and listed who
moved twice.

Reloads elsewhere: 0.11 s on the build server; 0.37 to 0.52 s, 0.90 s at worst
of 42, on GitHub's Windows machines.

Repeat it with
`cargo run --release -p rust_engine --features claw --example claw_bench`, on a
machine that does nothing else. The server comparison is by hand: build the
module with `--features claw`, publish it to a local database and call
`check_claw_door <seconds> <speed> <what the game got>`.

## Limits of the prototype

- A project can have 65,536 scripts. Any after that do not run.
- Undo does not take back a change to a script's row in the Inspector, as with
  every component until M18.2.
- An endless loop or endless recursion in a script hangs or crashes the
  editor.
- A new `[Node]` function appears in graphs after a restart.
- Not in the language yet: `ref`, structs, lists, `await`, events, calls from
  one script to another, `using`.
- Scripts run in the scene the editor started with, not in a second tab
  (M18.1), and not in an exported game.
- Of two scripts whose components have the same name, only the first by path
  gets graph nodes, and the terminal says so.
- `FindEntity` can find an entity that has no Transform. It is not `none`, but
  `is Entity` says no, because there is no position to give.
- The number 0.0 divided by an `int` that is 0 should be NaN. If the result is
  multiplied by another fixed number, `rustc` 1.100.1 makes it 0.0, in plain
  Rust as well. A block gives NaN, so this one case can differ between the two.
- `.claw-cache` grows by about 0.4 MB with every saved version.
- CI does not build the `claw` features. The tests are
  `cargo test -p claw` (part of the workspace run) and
  `cargo test -p rust_engine --features claw --test claw`.
