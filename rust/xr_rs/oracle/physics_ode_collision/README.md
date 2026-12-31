# Test rig for contacts between ODE's simple shapes

Compares `rust/xr_rs/src/physics/ode/collision.rs` with ODE's own `collision_std.cpp` and
`collision_util.cpp`, which are only in the history of the repository now (`8b49064a`), bit for bit: spheres, boxes, capsules, planes and
rays against each other, and the boxes around them.

    ./run.sh [thousands of runs per seed] [first seed] [seeds]
    ./mistakes.sh [text of a line in its list]

Needs Linux (or WSL) with `g++` 12 or later and `cargo`. Nothing here is part of the game build.

- `../physics_ode/common.sh` builds ODE as it was in C++, and
  `../physics_ode/rig.h` has what all rigs for ODE share.
- Most pairs are placed so that they touch or nearly do, often turned the same way or resting on each
  other. Some have exact ties, NaN, infinities or matrices that are no rotations.
- The number of contacts asked for goes from 0 to many. Compared are how many come back, all their
  numbers, the two shapes they name, and that nothing beside them in the caller's array is written.
- `mistakes.sh` plants mistakes in the Rust code one at a time and expects each to be noticed.

Known limits:

- g++ stands in for Microsoft's compiler.
- With NaN in it, `cullPoints()` can read a number that it never set. The rig makes that 0, as Rust has it.
