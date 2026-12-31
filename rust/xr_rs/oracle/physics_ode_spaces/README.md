# Test rig for ODE's shapes and spaces

Compares `rust/xr_rs/src/physics/ode/spaces.rs` and `shapes.rs` with ODE's own `collision_kernel.cpp`, `collision_space.cpp` and
`collision_transform.cpp`, which are only in the history of the repository now (`8b49064a`), bit for bit.

    ./run.sh [thousands of runs per seed] [first seed] [seeds]
    ./mistakes.sh [text of a line in its list, such as contacts:]

Needs Linux (or WSL) with `g++` 12 or later and `cargo`. Nothing here is part of the game build.

- `../physics_ode/common.sh` builds ODE as it was in C++, and
  `../physics_ode/rig.h` has what all rigs for ODE share.
- Each run does 30 to 180 random things to three bodies, three simple spaces and ten shapes: makes, moves, puts on
  bodies, into spaces and into transforms, collides and deletes them. After each, everything is compared, with pointers
  as the numbers of what they lead to.
- Among the shapes are the cylinders of the game, as `src/xrPhysics/dcylinder` had them. Its other two kinds, the level
  and the way of a fast shape, are in `../physics_world`.

Known limits:

- g++ stands in for Microsoft's compiler.
- What the game never calls, such as hash spaces, is not in Rust and not compared.
- That all memory is given back shows only under valgrind: `valgrind --leak-check=full ./ode_spaces_rig 0.1 3`.
- `may_touch` looks for a common body, as the C++ does, but `collide` does so again: leaving out the first cannot
  change a result, so it is not in the list of mistakes.
