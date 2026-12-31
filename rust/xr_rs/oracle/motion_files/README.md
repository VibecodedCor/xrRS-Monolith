# Test rig for the store of motions

Checks `rust/xr_rs/src/graphics/motion_file.rs` and `animation/store.rs`, through what the game has of
`SkeletonMotions.cpp` and `CKinematicsAnimated::Load`, against the C++ that did all of it before.

    ./run.sh [scenes per seed] [first seed] [seeds]
    ./motions_rig threads [rounds]
    ./mistakes.sh [numbers of the mistakes to try]

Needs Linux (or WSL) with `g++` and `cargo`. Nothing here is part of the game build.

- `build.sh` takes the old C++ out of the history (`../common/skeletons.sh`), with the few changes listed there, and
  today's from the engine. `stub/` has containers, names, shared memory and the game's files. It stops at wrong numbers.
- `main.cpp` plays scenes: a few random files, some damaged, and models that use them. They come and go, share files, have
  their bones in another order or not the same ones, bring their own motions or a file beside them with other parts of the
  body, and scripts give motions other marks. After each step both sides describe all models that are there: names, parts,
  definitions, marks, every key. Both must say the same, or both must stop the game.
- Where the old C++ read or wrote what is not there, there is nothing to compare. Rust must go on without harm or stop,
  and the log must say why.
- After each scene no file and no key may be left.
- `threads.cpp` loads the same files from several threads at once, as the prefetch thread and the main thread do,
  while others go through the bones of a part. Each file must be there once, and no part may ever miss a bone.
- `mistakes.sh` puts one mistake at a time into a copy of the Rust and expects the rig to fail.

## Known limits

- No real files: the game's are not in the repository.
- The old C++ looks at a part of the body behind the last one, in memory it has reserved but not written, and makes one
  if there happens to be a 0. The rig has it make one always.
- Not compared: checksums of keys, and keys that the flags of a motion do not ask for.
- Rust is built without the thread sanitizer, so the thread test only sees wrong results.
