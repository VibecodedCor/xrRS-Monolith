# Test rig for volumes of fog

Checks `rust/xr_rs/src/graphics/fog` with what the engine tells it of the world, `xrRender/FogVolumes.cpp`, against the whole of
`xrRenderDX10/3DFluid` from before (from git, `BASE` in `build.sh`).

    ./run.sh [levels per seed] [first seed] [seeds]
    ./mistakes.sh [numbers of the mistakes to try]

Needs Linux (or WSL) with `g++` and `cargo`. Nothing here is part of the game build.

- `scene.h` stands in for Direct3D, the shaders, the settings file and the things, people and lamps in the fog. For each drawing
  it writes down all that this depends on: targets, view, shader, textures, corners. Also all numbers for shaders, all that is
  cleared or made, and what the rest of the frame finds.
- `drawn.inc` has the calls for drawing as C++ did them for Rust before, so that both sides end in the same `scene.h`. In the game they are
  `real` in `fog/host.rs`, which the rig does not see.
- `main.cpp` makes random levels with up to three volumes, plays some frames, changes the size of the screen, and ends the level. All
  must be the same, bit for bit, and nothing may be left over. It also looks at what happens without memory on the card.

## Known limits

- D3DX is a stand-in that both sides use.
- Where textures are shown under their names is only compared when something is drawn, and after each volume.
- The rig leaves out of the old code: a box for looking for mistakes, which was put into a buffer but never drawn. It also fixes the
  order of the three random numbers of an emitter, which C++ does not.
- The old code set some numbers for things without parts, without drawing. The rig has none of those.
- The old code stopped the game if the card had no memory. Now there is no fog, and a line in the log.
