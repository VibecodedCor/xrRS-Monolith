# Test rig for Ogg Vorbis decoding

Compares `src/sound/vorbis` with the engine's own libogg and libvorbis (`sdk/include`), sample for sample. Needs
Linux, g++, Python 3 and cargo. Nothing here is part of the game build.

- `./build.sh` builds the rig. `prepare.py` copies the C sources and makes `long` 32 bits wide, as on Windows.
- `./run.sh [files] [first seed]` compares many files on all processors: encoded sound and made-up streams, a third of
  them damaged. Each is opened, read and moved about in as the engine does it and at random. Results, positions and
  bytes must be equal.
- `./rig scenes 1 <seed>` repeats one file (`VERBOSE=1`, `SAVE=file.ogg`), `./rig bench [runs]` measures the time.
- `ffi.rs` lets the rig call the decoder. `build.sh` puts it into a copy of the crate; the game does not have it.
- `./mistakes.sh [filter]` puts one mistake at a time into a copy of the Rust code and expects a difference.

What is not compared:

- Files on which the C crashes, reads outside its tables or never comes back (about 3 in 100 of the made-up and damaged ones). The
  rig keeps its reads inside the tables by the same limits that the Rust has.
- Anything after `OV_EBADLINK`. The C then goes on with half of its tables; the Rust keeps refusing.
- Files that the Rust does not take: floor 0, odd headers.
- Several sounds in one file if it is damaged: the C may refuse all, the Rust plays those in front of the damage. Nor a seek in one
  that is so short that it is on the page of its headers, with others behind it. Nor where
  the C is in such a file before the first seek.

Limits: g++ builds the C here, not Visual Studio. The one place where that could matter is the cosine table of the
transform, if Visual Studio works it out several numbers at a time. Check mode in the game would show it.
