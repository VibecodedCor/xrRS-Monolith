# Test rig for whole objects of the physics

Compares objects made of parts, joints and shapes with the C++ as it was at `8b49064a`, bit for bit. On one side everything is
as it was, ODE included, but for two crashes that `repairs.patch` takes out (see `plan/physics_takeover.md`). On the other the world, the
objects, their parts, joints and shapes, how they are built from a model, how they break and what an animation does with them are Rust's
(`rust/xr_rs/src/physics/shells.rs`, `building.rs`, `splitting.rs`, `parts.rs`, `joints.rs` and others), with the thin C++ that the game has now.

    ./run.sh [thousands of runs per seed] [first seed] [seeds]
    ./mistakes.sh [text of a line in its list]

Needs Linux (or WSL) with `g++` 12 or later and `cargo`. Nothing here is part of the game build.

- `side.cpp` is compiled twice with the engine's real files. `stub/objects_engine.h` has the rest of the engine; the level and the
  start of the engine are those of `../physics_world`, the comparison is `../common/two_worlds.h`.
- Each run puts up to four objects with random models (up to nine bones) into a level and lets the world step. In between it does
  what the game and the scripts do: pushes, hits, speeds, poses, animations, saving and loading, sizes, masses, sleeping, carrying,
  any setting of a joint, explosions, breaking apart. After each act and each step all bodies, bones and answers are compared.
- New memory is filled with zeros on the old side and with 0xCD on the new one, so that a forgotten number shows.

Known limits:

- g++ stands in for Microsoft's compiler, and the rig has no real models.
- Left out, because the old code crashed there or read what nobody had written: joints between parts that are both fixed (except
  ball and hinge), `full_control` with more than its 3 axes, `SetBreakable` on an active joint, an axis in the world for one that is not, the size of a sleeping object
  that is not active, and what is left of an object that was taken out of the world after it had split.
- Contacts that slow bodies down keep a pointer to the body. The old code wrote through it after the body was gone; Rust forgets
  it with the body, and the rig keeps such pointers away from the old code.
