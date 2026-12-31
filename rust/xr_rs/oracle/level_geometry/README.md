# Test rig for the geometry of a level

Checks `rust/xr_rs/src/graphics/level_geometry.rs` against `CRender::LoadBuffers` and `LoadSWIs` of `r4_loader.cpp` from
before: made-up `level.geom` files with vertices of all formats, indices and the windows of trees, in chunks of any order.
What goes to the graphics card, what is kept, what the log says and what is freed must be the same.

    ./run.sh [rounds per seed] [first seed] [seeds]
    ./mistakes.sh [numbers of the mistakes to try]

Needs Linux (or WSL) with `g++` and `cargo`. Nothing here is part of the game build.

## Known limits and differences

- The file is one window of memory. Moving windows over a large file is compared in `../file_system`.
- A file that ends too early or lacks its indices stops the game with a message now. The C++ read past the end or crashed.
