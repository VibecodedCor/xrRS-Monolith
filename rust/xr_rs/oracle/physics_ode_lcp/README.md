# Test rig for ODE's solver for contacts and joints

Compares `rust/xr_rs/src/physics/ode/lcp.rs` with ODE's own `lcp.cpp` (`src/3rd party/ode/ode/src`), bit
for bit.

    ./run.sh [thousands of runs per seed] [first seed] [seeds]
    ./mistakes.sh [text of a line in its list]

Needs Linux (or WSL) with `g++` 12 or later and `cargo`. Nothing here is part of the game build.

- `../physics_ode/common.sh` builds ODE as it was in C++, and
  `../physics_ode/rig.h` has what all rigs for ODE share.
- 1 to 70 unknowns, mostly few, with a matrix made the way the steppers make it. Some have no limits, some
  have one or two, some have no room at all, and some are the friction of a contact.
- Compared is everything the solver writes: the results, and the matrix, limits and lists that it leaves
  in another order. Also what it says when it gives up.
- `mistakes.sh` plants mistakes in the Rust code one at a time and expects each to be noticed.

Known limits:

- g++ stands in for Microsoft's compiler.
- Which way an unknown is driven if its `w` becomes exactly 0 on the way was never met in 3 million tries.
- Friction that depends on an unknown that is not there is not compared. The game leaves it to the C++, with a line
  in the log.
