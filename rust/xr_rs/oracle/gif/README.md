# Animated pictures (GIF)

Compares `rust/xr_rs/src/graphics/gif.rs` with what the engine had before: `GIFResource.cpp` of commit 54bace475^ and
giflib of commit d04de7473, which `build.sh` takes from git. The files are made at random, and each is read again twice
after some damage.

    ./run.sh [files] [first seed]
    ./mistakes.sh [text]

Rust differs on purpose in damaged files only: it refuses packed pixels that make no sense (giflib made some up), skips
words about a picture that have a wrong length, and goes on after a part without pixels.
