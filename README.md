# SURFSUP

A from-scratch Counter-Strike: Source–style 66-tick surfing game engine built completely in Rust for native Linux (`winit` + `wgpu` Vulkan + custom-styled `egui` overlay).

## Features
- **Exact 2004 CS:Source Physics (66-tick / `0.015s`):** Fixed-timestep simulation decoupled from render FPS with smooth camera interpolation, `sv_airaccelerate 150`, `sv_gravity 800`, `30 u/s` air wishspeed cap, standing (`32×32×72`) & crouched (`32×32×54`) AABB hulls, swept-AABB convex brush tracing (`DIST_EPSILON = 0.03125`), and Source `TryPlayerMove` / `ClipVelocity` ramp sliding.
- **TrenchBroom / Valve `.map` Loader:** Parses both Standard Quake and Valve 220 `.map` files into convex collision brushes (with axial bevel planes) and solid-colored lit 3D meshes. Includes [`surf.fgd`](surf.fgd) for authoring future levels in TrenchBroom on Linux.
- **Classic CS:S Surf Timer & Controls:** `trigger_start` (with `350 u/s` horizontal exit cap), `trigger_finish`, `trigger_fail`, `trigger_teleport` + `info_teleport_destination`, auto-bhop (`Space` or scroll wheel), crouching (`Ctrl`), `+left`/`+right` turnbinds (`Q`/`E` or `←`/`→`), instant restart (`R`), and persistent Personal Best saving (`surfsup_records.json`).
- **Battlefield 1–Inspired Modern HUD:** Crisp minimalist translucent dark HUD containing all classic surf telemetry (Timer, Zone badge, PB & delta, Horizontal Speedometer + acceleration color cue, Peak Speed, Strafe Sync %, Keypress visualizer, Crosshair, and a toggleable "How to Surf" guide). Every widget can be toggled live in the Pause menu (`Esc`).

## Running

```bash
cargo run --release
```

## Controls
- **`W A S D`** — Move / Strafe (**Tip:** on surf ramps, hold `D` on the left face or `A` on the right face—never hold `W`!)
- **Mouse** — Smooth camera steering
- **`Q` / `E`** or **`←` / `→`** — Keyboard `+left` / `+right` turnbinds
- **`Space`** (hold) or **Mouse Wheel** — Auto-bhop / Jump
- **`Ctrl`** — Crouch / midair crouch-jump
- **`R`** — Instant restart to Start Zone
- **`Esc`** — Pause / Settings / HUD toggles / Level Select

## Adding New Levels in TrenchBroom
1. Point TrenchBroom's Game Config FGD to `surf.fgd`.
2. Export/save your `.map` file into `levels/`.
3. Click **RESCAN LEVELS/** in the Level Select menu.
