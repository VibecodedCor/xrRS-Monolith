# Test rig for ODE's matrices and equations

Compares `rust/xr_rs/src/physics/ode/matrix.rs` with ODE's own `matrix.cpp`, `fastdot.c`, `fastldlt.c`,
`fastlsolve.c` and `fastltsolve.c` (`src/3rd party/ode/ode/src`), bit for bit.

    ./run.sh [thousands of runs per seed] [first seed] [seeds]
    ./mistakes.sh [text of a line in its list]

Needs Linux (or WSL) with `g++` 12 or later and `cargo`. Nothing here is part of the game build.

- `../physics_ode/common.sh` builds ODE as it was in C++, and
  `../physics_ode/rig.h` has what all rigs for ODE share.
- Matrices have 1 to 90 rows, mostly few, and some are not positive definite. What lies above the
  diagonal and behind the rows is filled with other numbers, and compared too.
- `mistakes.sh` plants mistakes in the Rust code one at a time and expects each to be noticed.

Known limit: g++ stands in for Microsoft's compiler.
