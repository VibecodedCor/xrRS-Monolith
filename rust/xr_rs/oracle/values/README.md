# Values of shader constants by name

**Does not build at the moment** (2026-12-29): the C++ between Rust and the game that it went through is gone, as shaders, states and what is set for
drawing are Rust as a whole. What it compares has not changed since it last ran without a difference, apart from the types of parameters.

Compares `src/graphics/values.rs`, as hooked into the engine by `Blender_Recorder_StandartBinding.cpp`, with the engine's C++ from
before (`BASE` in `build.sh`): some 200 binders for sun, fog, wind, scopes, matrices, bus lanes of mods and scales of details.

- `./run.sh [rounds] [first seed] [seeds]`
- `./values_rig speed`: ticks for telling the constants of a shader, before and now.
- `./mistakes.sh [numbers]`: the mistakes in `mistakes`, one at a time; every one must be noticed.

A round makes a table of constants with random names (also unknown ones, wrong types, small places), a random world, and tells the table
several times: with a new world, with the same, and with one lane of a mod changed. Compared are all bytes of all buffers, which buffers
are noted as changed, and which names are refused.

Not tried: frame 0, in which the C++ left some values at 0 because its "already done in this frame" marks start at 0; matrix names
declared as something that is no matrix. Values that are not a number count as equal, whichever bits they have.
