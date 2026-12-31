# Test rig for islands

Compares `rust/xr_rs/src/physics/islands.rs` with the C++ of `CPHIsland` as it was in `PHIsland.h` and
`PHIsland.cpp` at `8b49064a`, bit for bit. Islands inside a whole world are compared in `../physics_world`.

    ./run.sh [thousands of runs per seed] [first seed] [seeds]
    ./mistakes.sh [text of a line in its list, such as merge:]

Needs Linux (or WSL) with `g++` 12 or later and `cargo`. Nothing here is part of the game build.

- Uses ODE's own files, built by `../physics_ode/common.sh`, and `../physics_ode/rig.h`, which all rigs for ODE share.
- Each run does 30 to 180 random things to four islands with eight bodies and ten joints: adds and removes members,
  merges islands, adds the joints of contacts, steps, wakes, repairs and takes the islands apart. After each, everything is
  compared, with pointers as the numbers of what they lead to.
- The Rust uses its own steppers, the C++ those of ODE. The quick one works in a random order, which is the same for both here.

Known limits:

- g++ stands in for Microsoft's compiler.
- These islands have too few joints for the limits of the exact stepper. The tests in `islands.rs` have those.
- No step from numbers that grow without end: what comes out then is not a number, whose sign is up to the compiler.
- No island is merged without a body in it. The C++ then loses bodies at the next merge, and so does the Rust.
