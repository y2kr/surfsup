# surfsup

CS Source-style surfing in Rust for Linux.

## Run

Building the bundled audio backend requires CMake and a C++ compiler.

```bash
cargo run --release
```

## Controls

- `WASD` — Move / Strafe
- `Mouse` — Look / Steer
- `Q` / `E` or `←` / `→` — Turnbinds
- `Space` / `Scroll` — Jump (hold for auto-bhop with Surf rules enabled)
- `Ctrl` — Crouch
- `V` — Cycle through three knife inspections
- `Left click` / `Right click` — Slash / Stab (cosmetic)
- `R` — Restart
- `M` — Course Select Menu
- `F` — Fullscreen
- `Esc` — Pause / Settings / Keybinds
- `F9` — Toggle UI Admin in Course Select

## Tuning the UI

In Course Select, press `F9` and pick a look under **Presets**. Open **Tune**
to adjust colours, backdrops, layout, blur, typography and button motion.
With at least 1040 logical pixels of window width, switch between **Courses**,
**HUD** and **Pause** to preview a sample run without launching a level.
Changes save automatically in `surfsup_config.json`. An asterisk marks a
modified preset. **Reset preset** restores only the selected look.

The panel also contains camera settings and keybinds. Close it with `F9`
or `Esc`. While rebinding, `Esc` cancels the binding first. Starting a
course closes the panel. Pause still offers gameplay settings and keybinds,
and appearance editing stays in Course Select.

## Learning to airstrafe

Choose **03 - Airstrafe Tutorial** in Course Select. Run straight, jump on the
white strip, then release forward. Your momentum carries you across the first
gap. For the next two jumps, hold the strafe key and move the mouse smoothly
in the same direction. On the last jump, start left and switch both the key
and the mouse to the right at the top of the jump.

Each landing lines you up for the next lesson. A miss retries just that jump.
Restart returns to lesson one. The tutorial shows your current bindings even
when Surf Guide is off.

## Movement reference

Choose **Surf + auto-bhop** at the top of Course Select before
starting a run. With this enabled, holding jump keeps your speed through
successive landings. Surf rules also handle uphill and downhill landings,
ledge jumps, thin floor triggers and momentum through portals. Stair sliding
applies on `surf_` maps when the step is walkable and clear of triggers.

The default is **Local** at 66 tick. Both rulesets use 150 air acceleration
at 66 tick. The optional **100 tick** setting uses 800 with Surf rules and
150 with Local rules. Each combination tracks its own personal bests.
Existing records stay with Local at 66 tick.

Both modes use eight collision attempts per tick, ramp retracing and swept
trigger checks. The Rust implementation draws on the
[Source SDK movement loop](https://github.com/ValveSoftware/source-sdk-2013/blob/master/src/game/shared/gamemovement.cpp),
[Momentum Mod](https://github.com/momentum-mod/game/blob/develop/mp/src/game/shared/momentum/mom_gamemovement.cpp),
[MomSurfFix](https://github.com/GAMMACASE/MomSurfFix) and
[RNGFix](https://github.com/jason-e/rngfix/blob/master/tech.md).

The default 15 ms simulation step targets the local CS:S session on `surf_kitsune`.
The running server reported `sv_accelerate 5` even though the installed
`surf.cfg` requested 10. Air acceleration was 150, gravity was 800, and both
bunnyhopping options were off. The observed run speed was 250 units/s.

Run `cargo test kitsune_live_movement_samples` with `levels/surf_kitsune.bsp`
present to compare glass acceleration, coasting, and a drop onto the first ramp
against recorded CS:S positions. The ramp test aligns the first sample using
freefall time because `getpos` reports interpolated eye positions. These samples
cover one route and loadout. Materials without a specific friction mapping use
the standard multiplier of 1.

## Assets

The first-person butterfly knife uses the model, animations, and sound effects from “Butterfly Vanilla” by alton1k, embedded from `assets/butterfly/`.
