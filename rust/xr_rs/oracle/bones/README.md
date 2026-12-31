# Test rig for the bones of whole models

Checks `rust/xr_rs/src/graphics/animation/walk.rs`, which calculates all bones of a model in one call, through its C
interface (`src/Layers/xrRender/xr_rs_skeleton.h`), against the C++ of `d96e02ba`.

    ./run.sh [models per seed] [first seed] [seeds]
    ./mistakes.sh [numbers of the mistakes to try]
    ./bones_rig 200 1 speed       # times instead of comparisons; nothing else may run meanwhile

Needs Linux (or WSL) with `g++` and `cargo`. Nothing here is part of the game build.

- `build.sh` cuts the functions under test out of git by name, unchanged. Maths, keys
  and the core stub are those of `../animation`.
- `model.h` and `side.inc` are a small `CKinematicsAnimated` around them, `shared.h` has locks and
  shared memory that cost what the engine's cost.
- `main.cpp` makes pairs of random models of up to 64 bones and plays random motions on them: several files, up
  to 16 motions per bone, added channels, hidden bones, single branches, callbacks that make the matrix
  themselves, change other bones, hide some, or stop motions. Every matrix and the order of the calls must be
  the same bits (NaN only has to be NaN on both sides).
- `run.sh` does that. Then one thread calculates while another starts and stops motions: nothing may crash. And one hides
  bones: no bone may stay large (`./bones_rig 100000 1 hiding`). And one changes the callbacks: no bone may move, and
  none may be called that is gone (`callbacks`).
- The times are those of a level with some hundred models, each with its own motions: with the caches
  full, with those of the core empty and with all of them empty. The game is between the last two.

## Known limits

- The C++ here is built by `g++`, not by Microsoft's compiler.
