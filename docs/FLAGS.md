# CLI Flags

This engine currently uses runtime flags instead of a built-in `--help` command. Use the flags below after
`cargo run -p game_client --features asset-disk --`, or with `--features editor` for the editor.

## Editor

Default editor launch:

```powershell
cargo run --features editor
```

## Smoke run

```bash
cargo xtask smoke                              # all three runs, the usual way
cargo run -p game_client --features asset-disk -- --smoke --validate # one run by hand
```

`--smoke`
- Opens the window, draws 120 frames, resizes the window once, and exits
- Exits 1 with one line saying why when the window path did not work
- Reads and writes no user file; cannot be combined with `--headless`,
  `--replay`, `--connect` or `--bench-secs`

`--smoke-stream`
- With `--smoke`: the run also fails when it showed no streamed world
  (`cargo xtask smoke` gives it to the `world` run)

## Copies of unsaved work

`--autosave <seconds>`
- For the editor with `--headless`: copies unsaved work to `.autosave/` every so many seconds (0 is each frame), and offers
  what another run left there. Without the flag a headless run does neither. In a window the preference
  Editing ▸ Copy unsaved work every counts

## Samples for the table editor

`--sample-tables`
- For the editor with `--headless`: writes `content/data/beasts.table`, with 10,000 rows, and `content/data/climate.table`, a data
  asset, and lets the editor open them. The game has no such tables: the flag is for the pictures of `cargo xtask verify`, which runs it in a copy of the project

## Playing on a server

`--connect [<address> [<database>]]`
- Joins this server; what is missing comes from `net_config.ron` beside the program, then from the defaults

`--world <name>`
- With `--connect`: the database is a zone of this world, and gets the world's login. Not needed for the zone where players start, whose database has the world's name

`--net-id <name>`
- With `--connect`: plays as somebody else, with a login of this name. Together with `--world` it may begin in any zone, for tests

## The flight over the big world

```bash
cargo xtask big-world        # 8 x 8 km from a seed, into <target>/big-world, with its pak
cargo xtask big-world --cells 32 --painted   # a small one with four materials painted on it
cargo xtask big-world --cells 32 --rough   # a small one with bumps, on which sectors are farther off the heights
cargo xtask big-world --village   # 16 x 16 cells with 1,053 houses in the middle; an hour passes each minute
cargo xtask fly              # along the fixed path in a window, 133 s: nothing may be missing near the camera
cargo xtask fly --headless   # every frame of the path held to the limits of M16's gate
cargo xtask fly --headless --painted   # twice, over the plain and over the painted world: paint adds no draw call, and 100 MiB at most
cargo xtask fly --headless --late textures:-41,-41:40   # ... and it says so when a part of a cell comes 40 frames late
cargo xtask fly --headless --slow 1   # everything comes one frame (250 ms) late: the ground may be coarse, but have no hole
```

They start the standalone client in the folder of that pak, with these flags:

`--fly <file>`
- In a window of 1920 x 1080 pixels without a border, by the clock. It has to stay open and that large. The camera waits until the 5 x 5 cells around the start are whole, then for nothing. At the end it writes what each frame lacked and how long the main thread streamed, and exits. Reads and writes no user file

`--flight <second>`
- Needs `--headless`. The camera is where the path has it that many seconds from its start, and `--dt` farther in each frame. The culling of every frame is checked, and what it lacks

`--unchecked`
- With `--flight`: checks nothing, to time the frames. `cargo xtask bench big_world` does

`--late <ground | textures | collision | props>:<x>,<y>:<frames | never>`
- Needs `--headless`. That part of the cell is not there for so many frames after it is first asked for, or never. Ground is asked for long before the camera is near, collision about 6 frames: what is late by less is there in time. The props are the small ones of the whole sector that the cell is in

`--slow <frames>`
- Needs `--headless`. Whatever the streamer loads is used so many frames after it was asked for

`--whole-ground`
- Needs `--headless`. Draws the ground with every height wherever it is, without levels, sectors or skirts: slow, to compare the picture with

`--no-props`
- Needs `--headless`. A streamed world without its props, to compare pictures of the ground

`--level <0..3>`
- Needs `--headless`. Draws every mesh that does not bend at this level wherever it is, or at the next finer one that it has, and none is too small to draw. With 0 all are whole, to compare the picture with

`--supersample`
- Needs `--headless`, and cannot be combined with `--timings` or `--debug-view`. Draws each captured frame 16 times, each time moved by a part of a pixel, and captures the mean: what anti-aliasing is compared with

`--no-anti-aliasing`
- Needs `--headless`, in the editor build too. Draws without the anti-aliasing of the game, whatever the preset says. `cargo xtask verify` gives it to each scenario that does not ask for `anti_aliasing`

## Benchmark against the baseline

```bash
cargo xtask bench                 # every scene; compared when the baseline is this machine's
cargo xtask bench crowd           # one scene
cargo xtask bench --check         # fail when there is no baseline for this machine
cargo xtask bench --bless         # make this run the baseline
```

It runs the standalone client with these flags, which need `--headless`:

`--timings <file>`
- Writes the CPU, recording and per-pass GPU time of every frame as JSON

`--preset <name>`
- Takes the frame size, the post-processing and the shadow cascades' sizes from `presets/<name>.ron`; cannot be combined with `--size`

`--camera-path <file>`
- Flies the camera along timed positions and targets (`benchmarks/greybox.camera.ron` is one)

`--bench-world <n>`
- Adds `n` static boxes to the scene, of 50 meshes and 20 materials, always the same ones; made for `scenes/bench/bench.scene`

`--bench-lights <n>`
- Makes night and adds `n` lights over the boxes of `--bench-world`, which it needs: of four, three are point lights and one is a spot light

`--every-light`
- Each pixel goes through every point and spot light, not only through those near it: slow, to compare the picture with

`--hour <h>`
- Starts the scene's `Sky` at this hour, 0 to 24; the scene must have one

`--day-minutes <n>`
- With `--hour`: how many minutes a day of that sky lasts

`--offset <x>,<y>`
- Moves the whole scene, the cells that it streams and the camera, in metres, also in the editor. The cooked collision stays where it was
