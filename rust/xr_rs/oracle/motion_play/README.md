# Test rig for finding, starting and stopping motions

Checks `rust/xr_rs/src/graphics/animation/plays.rs` and `moves.rs`, through the thin class of today in
`src/Layers/xrRender/SkeletonAnimated.cpp`, against the C++ of `d96e02ba`.

    ./run.sh [models per seed] [first seed] [seeds]
    ./mistakes.sh [numbers of the mistakes to try]

Needs Linux (or WSL) with `g++` and `cargo`. Nothing here is part of the game build.

- `build.sh` takes all of the old `SkeletonAnimated.cpp` except loading, copying and the matrices of the bones, all of
  today's except loading and copying, and the stubs of the rig in `../animation`.
- `side.inc` is a small `CKinematicsAnimated` around the old code, `side_engine.cpp` one around that of today.
- `main.cpp` makes random models with bones, parts and up to four files of motions, then finds,
  starts, fades and stops motions in every way the game can, lets time pass, and has callbacks that
  start more, fade and close others, or move time on themselves. After every step the whole pool, all lists with their
  order, what the game was told and the numbers returned must be the same.
- `mistakes.sh` puts one mistake at a time into a copy of the Rust and expects the rig to fail.

## Known limits

- One thread. Two are in `../bones`.
- When the game closes motions of the very list that is being gone through, the old C++ can run past its end and crash.
  Rust stops at the end. Not tested.
- The C++ does not look whether a part has room for a 65th motion and overwrites its own counter.
  Rust does not start that motion. The rig stays below that.
- For a part with a bone that the model does not have, Rust stops the game with the message that the
  C++ has for it; the C++ itself reads past its list of bones. Not tested.
