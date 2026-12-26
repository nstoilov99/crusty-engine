# CLI Flags

This engine currently uses runtime flags instead of a built-in `--help` command. Use the flags below after `cargo run --`.

## Editor

Default editor launch:

```powershell
cargo run --features editor
```

Enable benchmark tools inside the editor UI:

```powershell
cargo run --features editor -- --editor-benchmark-tools
```

`--editor-benchmark-tools`
- Shows `File > Benchmark > Load Benchmark Scene`
- Shows `File > Benchmark > Run CPU Benchmark`
- Makes `content/scenes/benchmark.scene.ron` visible in the asset browser

## Smoke run

```bash
cargo xtask smoke                              # both builds, the usual way
cargo run -p game_client -- --smoke --validate # one run by hand
```

`--smoke`
- Opens the window, draws 120 frames, resizes the window once, and exits
- Exits 1 with one line saying why when the window path did not work
- Reads and writes no user file; cannot be combined with `--headless`,
  `--replay`, `--connect`, `--benchmark` or `--bench-secs`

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
- Takes the frame size and the post-processing from `presets/<name>.ron`; cannot be combined with `--size`

`--camera-path <file>`
- Flies the camera along timed positions and targets (`benchmarks/greybox.camera.ron` is one)

`--bench-world <n>`
- Adds `n` static boxes to the scene, of 50 meshes and 20 materials, the same ones for the same `--seed`; made for `scenes/bench/bench.scene`

`--offset <x>,<y>`
- Moves the whole scene and its camera, in metres; not for a scene that streams its cells, nor with `--camera-path`

## Benchmark Runner

Run the benchmark directly:

```powershell
cargo run --release -- --benchmark
```

Useful benchmark flags:

`--benchmark`
- Starts the dedicated benchmark runner instead of the normal app/editor.

`--uncapped`
- Requests `Immediate` present mode for the benchmark so it is less likely to track display refresh pacing.

`--warmup <frames>`
- Number of warmup frames before sampling begins.

`--samples <frames>`
- Number of sampled frames written into the report.

`--seed <value>`
- Random seed used for deterministic benchmark content generation.

`--entities <count>`
- Requested benchmark entity count when the generated benchmark scene is used.
- If `content/scenes/benchmark.scene.ron` already exists, that saved scene takes precedence.

`--width <pixels>`
- Benchmark window width.

`--height <pixels>`
- Benchmark window height.

Example:

```powershell
cargo run --release -- --benchmark --uncapped --warmup=100 --samples=500 --seed=42 --width=1920 --height=1080
```

## Notes

- Benchmark UI/tools are hidden in normal editor runs unless `--editor-benchmark-tools` is present.
- Benchmark reports are written to `benchmarks/baseline_*.ron`.
