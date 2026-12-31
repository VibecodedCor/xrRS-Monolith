# Test rig for the reverb environments

Checks `rust/xr_rs/src/sound.rs` against the engine's former `src/xrSound/SoundRender_Environment.cpp`, taken out of git.

    ./check.sh [first seed] [seeds] [library files] [blend calls] [real sEnvironment.xr]

Needs Windows, Git Bash, Visual Studio's C++ compiler and cargo. Nothing here is part of the game build.

- `build.sh` builds `oracle.exe` with the flags of `xrSound.vcxproj`, Release-AVX x64 (`/O2 /arch:AVX /fp:precise /MD`),
  without `/GL`. `SoundRender_Environment.cpp`, `LzHuf.cpp` and `FS_impl.h` are compiled as they are. `IReader`, its
  chunk functions and `clamp` are cut unchanged out of `FS.h`, `FS.cpp` and `vector.h`.
- `stub/` stands in for the rest: engine types, string pool, a file system of one memory block, the unused `IWriter`.
- `main.cpp` makes library files and blend calls, runs the C++ on them and records input and result.
- `tests/sound_oracle.rs` repeats a recording in Rust. `sample.bin` (`oracle sample.bin 7 100 100`) is a small one that
  every `cargo test` checks; `check.sh` makes large ones and deletes them afterwards.

All numbers are compared bit for bit. Where both sides are NaN, different NaN bits are counted but allowed.

Limits: damaged files are only made without compressed chunks, because the C++ unpacker returns its previous buffer when
a chunk's stated size is 0 and the program then frees memory twice. "C++ crashed" depends on 64 KB of zeros the rig puts
behind the file. The engine is linked with whole-program optimisation, which this rig does not repeat.
