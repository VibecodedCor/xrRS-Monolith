# AVI films

Compares `rust/xr_rs/src/films/avi.rs` with `src/xrEngine/tntQAVI.cpp` of commit b6f6b833. Random files, some of them
damaged, are watched at odd moments, with and without a second film for the alpha. Windows is a stand-in: it reads RIFF
files as Microsoft describes it, and its codec writes down everything it is asked for. Both have to ask for the same and
show the same.

    ./run.sh [films] [first seed]
    ./mistakes.sh [text]

Rust differs on purpose: a picture that is missing in the file or that the codec refuses leaves the last one, where the
game ended or read from anywhere, and a film whose alpha cannot be played is refused. What Windows does itself is not checked here.
