# Compiling shaders

Compares `src/graphics/shader_compile.rs`, as hooked into the engine, with the engine's own C++ from before (`CRender::shader_compile` in
`r4.cpp`): what a shader is compiled with for random settings, the name of its file in the cache, whether the file there is used,
files that came with the game, damaged and old files, included files, what is written and said. `scene.h` has a stand-in for the
compiler whose code says what it was given, and a disk in memory. The graphics card takes every shader. What a shader wants cannot be read here.

- `./run.sh [rounds] [first seed] [seeds]`: the engine of now against the C++ of before.
- `./mistakes.sh [numbers]`: the mistakes in `mistakes`, one at a time; every one must be noticed.

The rig found that a file that is not there was closed as if it were. The real compiler is not part of it.
