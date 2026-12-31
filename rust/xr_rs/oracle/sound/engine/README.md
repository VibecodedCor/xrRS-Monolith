# Test rig for the sound engine

Plays random games on the engine's sound code (`rust/xr_rs/src/sound` behind `src/xrSound/Sound.h`) and on the C++ that it was before
(commit `8b49064a`), and compares everything that comes out.

    ./run.sh [games] [first seed] [frames per game]     300 games of 200 frames take about half a minute
    ./mistakes.sh [text]                                puts mistakes into the Rust and expects them to be found
    ./rig <seed> <frames> -xr_rs_snd_44100_only -v       one game, with everything it does. Without the option, it plays more sounds than the C++
    ./rig <seed> <frames> -threads                      one game while three other threads play, ask and end sounds

Needs Linux (or WSL) with `g++`, `python3` and `cargo`. Nothing here is part of the game build.

## What is in here

- `build.sh` compiles the real files of `xrSound`, and those of `xrCDB` for the ray casts, into two programs.
  `plain` is the old C++ out of git, without any Rust and with the real libvorbis. `rig` is what the game gets. `prepare.py` lists the few words it changes because only
  Microsoft's compiler accepts them. `ONLY_RIG=1` leaves `plain` as it is.
- `sounds.cpp` makes the sound files, 400 real ones, once, into `pool/`.
- `stub/` stands in for the rest: OpenAL, which writes down every call, plays buffers by the rig's clock, has several
  devices that come, go and fail to open, and only so many voices; the parts of xrCore; the file system.
- `main.cpp` is the game. It takes sound files from the pool, makes reverbs and levels, then plays, moves, stops, rewinds, pauses, chains
  and changes sounds at random. Half of the games also put impossible numbers (NaN, infinity) where the game
  itself never should.
- `game.sh` plays one game on both. The programs print a hash over every OpenAL call with its data, every sound
  the AI hears, every answer to the game and the state of every sound after every frame. All bits count.
  `rig` also checks at the end that every file is closed and every owner let go.
- `run.sh` also plays a tenth of the games with sounds at every sample rate, and with other threads. Nothing can be compared there, but
  the game must come to its end, and OpenAL must get whole samples and only one rate in a voice. Under
  `valgrind` it finds nothing, with and without them (December 24, 2026).

## Known limits

- The rig cannot see what comes from Microsoft's compiler, or from OpenAL Soft.
- Where the C++ itself crashes there is nothing to compare, so `main.cpp` keeps away from rays from impossible places.
  About one game in a hundred still does, on an attached file that has no sound or when no voice is free. It is counted as skipped.
- About one game in five ends early at an assertion of the engine. Both sides must then stop at the same one.
  One is gone: a sound that is played again while the device changes (`rendering`). There only what came before is compared.
- What the C++ does at the very end to sounds that nobody holds is left out: both sides stop all of them first.
- Files that only Rust refuses are not in the pool. The tests in `src/sound/engine/files.rs` have them, and loading on many threads.
