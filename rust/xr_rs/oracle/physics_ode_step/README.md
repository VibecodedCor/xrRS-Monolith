# Test rig for ODE's steppers and joints

Compares `rust/xr_rs/src/physics/ode/step.rs`, `quickstep.rs` and `joints.rs` with ODE's own `step.cpp`,
`quickstep.cpp`, `joint.cpp` and `dxStepBody` (`util.cpp`), as they were in commit `8b49064a`, before they were deleted here, bit for bit.

    ./run.sh [thousands of runs per seed] [first seed] [seeds]
    ./mistakes.sh [text of a line in its list, such as exact:]

Needs Linux (or WSL) with `g++` 12 or later and `cargo`. Nothing here is part of the game build.

- `../physics_ode/common.sh` builds ODE as it was in C++, and
  `../physics_ode/rig.h` has what all rigs for ODE share.
- Each run makes a group of bodies in any pose and speed, with all eight kinds of ODE's joints (contacts, hinges, sliders and so on) between them and
  to the ground, and takes a few steps one after the other. Between steps, motors change and limits go away.
- Compared is everything a step changes: places, turns, speeds and forces of the bodies, the forces that the
  joints keep for the next step or report, all that a joint knows, the numbers given to both, and which shapes were told to move.
- The joints are also compared after they are set up, and measured after each step.
- The quick stepper puts its rows in a random order. Rust gets that of the C++ for this (`same_shuffle` in `rig.h`). In the game it has its own.
- `mistakes.sh` plants mistakes in the Rust code one at a time and expects each to be noticed.

Known limits:

- A joint can write a row more than it asked for (see `SPARE_ROW` in `step.rs`). After the last joint the C++ then
  writes over its own lists, and it crashed here. So the first and the last joint are contacts, which never do that.
- g++ stands in for Microsoft's compiler.
- A joint whose friction depends on a row that is not there is not compared. The C++ reads stray memory then.
  Rust gives that row no force and writes a line to the log.
