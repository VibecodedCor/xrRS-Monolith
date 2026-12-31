# Test rig for texture descriptions

Checks `rust/xr_rs/src/graphics/texture.rs`, through the engine's own hook-up in
`src/Layers/xrRender/TextureDescrManager.cpp`, against the C++ as it was before the values of shaders moved to Rust.

    ./run.sh [folders per seed] [first seed] [seeds]
    BASE=5c003d8c ./run.sh     # against older C++
    ./mistakes.sh [numbers of the mistakes to try]

Needs Linux (or WSL) with `g++` and `cargo`. Nothing here is part of the game build.

- `build.sh` takes `TextureDescrManager.cpp` whole and `STextureParams::Load`. The file reader is the engine's own, from
  the rig in `../motion_files`.
- `side.inc` has folders of files in memory in place of the engine's file system.
- `main.cpp` makes `.thm` and `.ltx` files for a few textures in two folders: chunks missing, twice, in any order or
  with wrong sizes, files cut off or with a wrong byte, unknown modes, names that are too long. It compares every
  answer about every texture, what the log says about repaired sizes, and whether the game stops.
- `mistakes.sh` puts one mistake at a time into a copy of the Rust and expects the rig to fail.

## Known limits

- Listing and opening the files, and reading the `.ltx` text, are not part of this. They have their own rigs.
- A damaged file goes to the C++, which reads it once more, so sizes it repairs are only in the log once.
