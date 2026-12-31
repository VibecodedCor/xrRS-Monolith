# Test rig for ODE's bodies and lists

Compares `rust/xr_rs/src/physics/ode/bodies.rs` and `making.rs` with ODE's own `ode.cpp` and `dxProcessIslands`
(`util.cpp`), as they were in commit `8b49064a`, before they were deleted here, bit for bit.

    ./run.sh [thousands of runs per seed] [first seed] [seeds]
    ./mistakes.sh [text of a line in its list, such as lists:]

Needs Linux (or WSL) with `g++` 12 or later and `cargo`. Nothing here is part of the game build.

- `../physics_ode/common.sh` builds ODE as it was in C++, and
  `../physics_ode/rig.h` has what all rigs for ODE share.
- Each run does 20 to 120 random things to two worlds, seven bodies and twelve joints: makes, moves, pushes, joins,
  takes apart and deletes them, and steps the worlds. After each, everything is compared, with pointers as the numbers
  of what they lead to.
- `mistakes.sh` plants mistakes in the Rust code one at a time and expects each to be noticed.

Known limits:

- g++ stands in for Microsoft's compiler, and shapes are only stand-ins that note what they are told.
- That memory is given back is not compared.
