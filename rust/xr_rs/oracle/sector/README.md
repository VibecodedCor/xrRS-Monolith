# Test rig for sectors and portals

Checks `rust/xr_rs/src/graphics/sector.rs`, through `src/Layers/xrRender/r__sector.cpp`, against the C++ that the engine had for it
(commit 8b49064a). What is seen through the openings is compared in the rig `scene`, which makes its levels with `levels.h` from here.

    ./run.sh [levels per seed] [first seed] [seeds]
    ./sector_rig 100 1 speed    # nanoseconds for a question
    ./mistakes.sh [numbers of the mistakes to try]

Needs Linux (or WSL) with `g++` and `cargo`. Nothing here is part of the game build.

- `build.sh` takes the file whole, `CFrustum`, `FixedMAP` and the file reader. For the original it also takes `LoadSectors` and what that
  needs of the collector of triangles. The maths comes from the rig in `../animation`.
- The camera walks through each level: which sectors the game is told of, and which one counts for the picture.
- `side.inc` is a small renderer around that code.
- Rays, boxes and frustums ask the engine's own collision model, and portals and spheres its own occlusion
  buffer. Both are Rust, used by both sides here; the first is checked in `../cdb`.
- `levels.h` writes the chunks of levels of up to 64 rooms with openings of three to six corners, standing and lying, with
  floors, ceilings, loose walls and occluders. Some files are damaged: both sides have to refuse the same ones.
- `main.cpp` compares what each of the functions that look for sectors gives.
- `mistakes.sh` puts one mistake at a time into a copy of the Rust and expects the rig to fail.

Other rigs use the headers that `build.sh` puts into `gen/cpp`.

## Known limits

- Compressed chunks of sectors are not tried here. The reader has them in its own rig.
- Different on purpose, where the C++ read outside its lists or crashed: a portal that leads nowhere when the sector of
  the camera is looked for, a sector with a portal that is not there and a portal of more than six corners, which now make
  the level invalid, and a point that is not a number, for which the C++ took what the last ray had hit. Now it is in no
  sector.
