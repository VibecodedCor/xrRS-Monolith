# Test rig for what the renderer makes for itself

Checks `rust/xr_rs/src/graphics/targets.rs` through the engine's own hook-up in `r4_rendertarget.cpp` and
`xr_rs_targets.h`: the pictures that the renderer draws into, its shaders and the corners it draws, against the
constructor of `CRenderTarget` from before.

    ./run.sh [rounds per seed] [first seed] [seeds]
    ./mistakes.sh [numbers of the mistakes to try]

Needs Linux (or WSL) with `g++` and `cargo`. Nothing here is part of the game build.

- `build.sh` takes the constructor and the members of the class from the engine, as it was and as it is.
- `main.cpp` replaces what the constructor calls with a list of the calls, and compares the lists over random settings:
  names, sizes, formats, samples, and which member each thing goes to. The graphics card of the new side refuses every view it was asked
  for, because then Rust says what it wanted. At the end all must be given back.

## Known differences

- `ssfx_hud_skin0` to `4` are not made any more. Nobody drew with them.
- Targets are made before shaders. Shaders look for targets by name, and make an empty picture if there is none yet.
- With MSAA the two targets whose samples are put together in the end have the colors of the targets they go into. They used
  to follow the setting for HDR, which can be changed in the console long before the renderer starts anew with it.

The pictures that the engine fills itself are compared in `../made_pictures`.
