# Test rig for wallmarks

Checks `rust/xr_rs/src/graphics/wallmark.rs` against the C++ that had the marks before (commit 8b49064a).

    ./run.sh [levels per seed] [first seed] [seeds]
    ./mistakes.sh [numbers of the mistakes to try]
    ROOM=16384 ./build.sh && ./wallmark_rig speed 3000     # the time of a frame with so many marks

Needs Linux (or WSL) with `g++` and `cargo`. Nothing here is part of the game build.

- `build.sh` takes the old `WallmarksEngine.cpp` whole, `CFrustum` and `CDB::Collector`. Only 50 triangles are drawn at
  once, instead of 16384, so that marks come in pieces. The maths comes from the rig in `../animation`.
- `renderer.inc` is a small renderer around that code, which notes what is drawn and counts who holds a picture.
- `engine_marks.inc` calls Rust as the engine does, and passes what Rust draws (`../common/painter_watch.h`) on to that renderer.
- `collision.h` stands in for the classes of the collision library. The search in a box is the real one, in Rust, for both sides. It is
  checked in `../cdb`.
- `main.cpp` makes levels of flat and bumpy pieces, with corners that are there twice or nearly so, holes, third
  triangles on an edge and triangles without area. It puts marks on them, also next to earlier ones and off the
  ground, lets time pass and draws them. After every step it compares all lists, the corners of a new mark and everything
  that is drawn.
- `mistakes.sh` puts one mistake at a time into a copy of the Rust and expects the rig to fail.

On 2026-12-25 a frame with 3000 marks took 64 microseconds, 116 before; with 300, 9 and 12.

## Known limits

- One thread. The game adds marks while others are drawn; Rust has a lock.
- The order of the sectors in a list was up to a hash table in C++. The rig gives it that of the Rust: what came first is first.
