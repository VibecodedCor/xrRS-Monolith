# Test rig for the rules of the game

Plays random scenes with the game's own code from `src/xrGame`, with the C++ alone and with the Rust from
`rust/xr_rs/src/rules` hooked in, and compares everything that happens. Every piece has its own rig.
`python3 prepare.py` lists them, with what each of them plays.

    ./run.sh <piece> [scenes] [first seed] [steps per scene]    1,000 scenes take a minute or so
    ./mistakes.sh <piece> [text]                                puts mistakes into the Rust and expects them to be found
    gen/<piece>/rig <seed> <steps> -xr_rs_<piece>_check         one scene, with everything it does

Needs Linux (or WSL) with `g++`, `python3` and `cargo`. Nothing here is part of the game build.

## What is in here

- `build.sh` compiles the real files into two programs. `plain` is built without `XR_USE_RUST`, so it has no Rust at all.
  `rig` is what the game gets, and takes the options `_off` and `_check`. With `OLD=<src folder of an older commit>` it adds
  `old`, to see that the C++ itself still does the same. Set `OLD` for `run.sh` too.
- `prepare.py` copies the real files of a piece and changes a few words for g++. Which files those are, what is left out of
  them and changed in them is in `pieces/<piece>.py`, with the tools from `rig.py`.
- `stub/<piece>.h` stands in for the rest: people and items with only the fields that are needed. `stub/common.h` and
  `stub/main.h` are the same for all pieces, with a config made up by the rig.
- `noise.sh` plays with another thread that draws from `::Random` too, as in the engine (`stub/noise.h`).
- `<piece>.cpp` is the game. It makes up the config and the people from the seed, lets things happen, and prints all of it
  after every step.
- `ORIGINAL` in `pieces/<piece>.py` names the commit with the C++ of a piece that the engine has only in Rust now. It has
  one mode.
- `JOINED` there names the commit whose C++ calls the Rust, once the engine's own has become something that g++ can't build
  without half the game. The Rust that plays is always today's.
- `mistakes.<piece>` has the mistakes. A star means that the game would go on just the same, so only the check mode can tell.

## A new piece

Several people add pieces at the same time, so nothing that all share needs a change for a new one. It brings its own
files: `pieces/<piece>.py`, `stub/<piece>.h`, `<piece>.cpp` and `mistakes.<piece>`. `pieces/<piece>.py` has

- a text at the top that says what the rig plays, for the list,
- `FILES`, the real files,
- `STUBS`, stand-ins of other pieces that this one includes too, if any,
- `RUST`, the folder in `rust/xr_rs/src` with its Rust, if that is not `rules`, and `NEEDS`, what else of the crate that uses,
- `change()`, which may cut functions out of the files with `only` and `without`, or change their text in `found`.

If the config needs another kind of line, `stub/<piece>.h` can define `RIG_CONFIG_EXTRA` before it includes `common.h`.

## Known limits

- The rig cannot see what comes from Microsoft's compiler or its runtime.
- The people and items are stand-ins, so whether the real classes give the hook-up access to what it uses is only seen by
  the PC build.
- The tables between ranks, reputations and communities are filled with made-up numbers. How the game reads them from the
  config is not part of this.

The piece `characters` builds up to commit a70d0bcbb: since then Rust reads the lists and asks the scripts itself, for which this rig has no game.
