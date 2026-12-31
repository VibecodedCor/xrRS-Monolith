# Test rig for skeleton animation

Checks `rust/xr_rs/src/graphics/animation.rs`, through its C interface (`src/Layers/xrRender/xr_rs_plays.h`), against
the C++ of `d96e02ba`.

    ./run.sh [models per seed] [first seed] [seeds]
    ./mistakes.sh [numbers of the mistakes to try]

`./anim_rig 40 1 speed` compares nothing but the time: ticks per bone of the original and of Rust, in turns, for bones
with 1 to 4 motions.

Needs Linux (or WSL) with `g++` and `cargo`. Nothing here is part of the game build.

- `build.sh` cuts the old functions out of git by name, unchanged. The keys, `CBlend`, `SKeyTable`, the channels and the
  maths come from the engine's own headers.
- `side.inc` is a small `CKinematicsAnimated` around them: bones, blends and motions, no files, no models.
  `side_plain.cpp` compiles it, `side_engine.cpp` is the same model with Rust. `today.h` and `files.h` make skeletons and motion files for this and
  other rigs.
- `main.cpp` makes pairs of random models and plays random motions on them: smooth, jumping and
  meaningless turns, 8 and 16 bit places, motions of one key, up to 16 motions in a channel, tiny,
  negative and NaN strengths, time running backwards, hidden bones, and callbacks that change their
  motion or update the other model. After every frame all blends, lists, matrices, the box and the
  sphere must be the same bits (NaN only has to be NaN on both sides). Every other model runs with
  denormals as zero, as the engine's threads do.
- `mistakes.sh` puts one mistake at a time into a copy of the Rust and expects the rig to fail.

## Known limits

- The C++ here is built by `g++`, not by Microsoft's compiler.
- Not covered: the way over the whole skeleton (`../bones`), starting and stopping (`../motion_play`) and the files
  (`../motion_files`).
- One thread.
