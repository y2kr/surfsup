# surfsup

CS Source-style surfing in Rust for Linux.

## Run

Building the bundled audio backend requires CMake and a C++ compiler.

```bash
cargo run --release
```

## Kitsune checkpoints

Tap **R** to retry the current color stage. Hold **R** for 0.6 seconds to
return to the spawn room and reset the run. The timer keeps running on
stage retries after Red. Red is the course start zone.

These controls follow your Restart binding. If you use the scroll wheel,
scroll to retry and choose **Restart Map** in the pause menu for a full reset.

## Hot reload

Run this once from the checkout where edits will be made.

```bash
cargo run --release --features hot-reload
```

- Save a shader in `src/renderer/` or an active `.map` or `.bsp` in `levels/` to reload it in place.
- Edit `surfsup_physics.json` to tune movement. Try setting `gravity` to `400`. Set it back to `null` to use the normal rules.
- Edit `theme`, `theme_tuning` or `hud` in `surfsup_config.json` for live styling. Change tick rate and movement rules in Course Select.
- Edits to Rust files under `src/`, the Cargo manifest, lockfile or build script trigger a background build. A failed build leaves the game running. Check the terminal for errors.

Successful builds reopen the game. Map reloads and restarts restore the course, position, velocity, camera and pause state when compatible. The run timer and tutorial progress reset. Development records go to `surfsup_dev_records.json`.

The normal release build excludes the watcher and physics overrides. Development builds may stutter during compilation or GPU uploads.
