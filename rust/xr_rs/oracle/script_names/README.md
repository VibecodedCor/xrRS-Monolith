# Is there still everything that scripts used to have?

    ./check.py                          # says what is missing, new or different; fails if that is not on purpose
    ./check.py --scripts <folder>...    # and whether these scripts have words for what is gone, besides those of gamedata/scripts
    ./check.py --before <commit>        # another version to compare with

It lists all functions, modules, classes with what they are derived from, constructors, methods, properties, numbers and the names of `clsid`, and
compares them with 8b49064a, the last version in which C++ offered everything. It takes two seconds, and up to a minute if the Rust has changed.
It needs `cpp` and `cargo`, no Windows and no game.

* C++ (`cpp.py`): the compiler's preprocessor does macros and conditions, then the registrations are read as text, beginning with
  `export_classes`. What that does not reach is not offered. Something that it cannot read is an error, not left out.
* Rust: `src/scripts/roll.rs` runs all registrations for real, and in this test build `bind/whole.rs` and `bind/offer.rs` tell a list instead of Lua.
  A function of Rust that offers something and is not in `roll.rs`, or that C++ never calls, is an error too.

`meant` has the differences that are on purpose, with the reason. Add yours there, line by line as `check.py` prints them.

What it does not see: whether a function does the same (that is for the other rigs), of what kind the arguments are, and how many a method takes that
C++ names without a cast if headers do not agree on it. The numbers in `story_ids` and `spawn_story_ids` come from configs. A number that C++
writes as the name of a constant is only compared by its name.
