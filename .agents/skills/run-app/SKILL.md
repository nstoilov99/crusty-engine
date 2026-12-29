---
name: run-app
description: Launch this engine's editor, standalone client, locomotion demo or multiplayer loop, smoke-test it in a real window (`cargo xtask smoke`), and capture screenshots for visual checks. Use when a change must be seen running, not just compiled.
---

## Launch

```bash
cargo run -p game_client --features editor                           # editor
cargo run -p game_client --features asset-disk                        # standalone (default scene, HUD)
cargo run -p game_client --features asset-disk -- --scene scenes/locomotion_demo.scene     # standalone, offline demo (WASD, Shift, Space, mouse orbit)
cargo run -p game_client --features asset-disk -- --scene scenes/locomotion_demo.scene --stress-anim 300   # 300 animated characters
cargo xtask bench                                                    # frame times against the baseline
```

Editor demo path: open `scenes/locomotion_demo.scene` → F5 plays, Escape/F1
releases the mouse. Flags: `docs/FLAGS.md`.

Local server (needs the `spacetime` CLI): `cargo xtask host`, which prints the
command that joins it. Packaged multiplayer loop on Windows:
`cargo xtask package scenes/main.scene` then `scripts/host_local.ps1` (the same server,
and launches the exported client); `scripts/smoke_packaged.ps1` is the
deterministic packaged smoke test. Runbook: `docs/roadmap/M9.5-COOP-RUNBOOK.md`.

## Smoke run (no human at the keyboard)

```bash
cargo xtask smoke     # the game, a streamed world and the editor, each in a real window; exit 0 = all passed
cargo xtask verify    # headless scenarios against golden images; exit 0 = all match
cargo xtask verify --packaged   # those that a packaged game can run, from a package
```

`smoke` builds both clients, does three runs, each for 120 frames with one resize under
the validation layer, and ends them itself. On Linux the window is on a
virtual display (`xvfb-run`, lavapipe), so it needs no screen; on Windows it
opens two windows on the desktop, one after the other, and needs the
validation layer (the LunarG SDK). A failure
prints the end of the log and its path (`target/smoke/<game|editor>.log`,
under cargo's target directory). It writes no user file.

For one run by hand, with other flags, on Linux as `smoke` starts it:

```bash
export CMAKE_POLICY_VERSION_MINIMUM=3.5                 # a bare cargo build needs it with CMake 4; xtask sets it itself
cargo build -p game_client --features editor            # build first; never wrap the build in a timeout
env -u WAYLAND_DISPLAY VK_LOADER_DRIVERS_SELECT='*lvp*' WINIT_X11_SCALE_FACTOR=1 \
  xvfb-run -a -s "-screen 0 1920x1080x24" ./target/debug/game --smoke --validate
```

Without `-u WAYLAND_DISPLAY` a run inside a desktop session opens on the
real screen.

No logger is installed: only `println!` output and panics reach the log. A
windowed run without `--smoke` never ends by itself and rewrites
`editor_layout_crusty.ron` and `window_config.ron`; do not commit that churn.
The editor starts with its start screen on top: Escape closes it, and
`(show_start_screen: false)` in `editor_prefs.ron` keeps it away.

## Screenshots (Windows)

```bash
pwsh scripts/screenshot.ps1 -TitleMatch "Rust Game Engine" -Out .scratch/shot.png
```

Matches a top-level window by title substring (floating dock windows have
their own titles). Read the PNG back to look at it; for a comparison against
a reference or a UI-quality verdict, hand both images to Codex per *Visual
Changes and Computer Use* in `CLAUDE.md`.

## Report

State what was verified live (which host, which scene, what you did) apart
from what is test-proven; the roadmap close-out keeps those columns separate.
