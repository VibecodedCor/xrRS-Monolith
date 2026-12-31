# Compile check of the engine's C++

Visual Studio is not to be had in the cloud, so leftovers such as a use of a member that has moved into Rust used to show only on the
PC. `check.py` lets clang read the files of a project as Visual Studio would, does the same with a commit that is known to build, and
reports the errors that are new.

	apt-get install -y clang mingw-w64-x86-64-dev g++-mingw-w64-x86-64-posix    # once; if it finds nothing, apt-get update first
	apt-get install -y libclang-18-dev llvm-18-dev                              # once; the number is that of clang --version
	cd rust/xr_rs/oracle/compile_check
	./check.py --base 8b49064a xrGame                             # all files of a project
	./check.py --base 8b49064a --changed xrGame xrEngine          # only what changed, and the files that include it
	./check.py --base 8b49064a --link xrGame xrEngine             # also functions that are called and have no body any more
	./check.py --shared xrGame xrEngine                           # only what C++ and Rust hand each other wrongly, in all files

The projects are the folders below `src` that hold a `.vcxproj`: xrEngine and xrGame.
The files of xrServerEntities belong to xrGame. Files, include folders and defines come from the project file, for the
configuration `Release-AVX` (`--config` for another). The working tree is read as it stands, committed or not.

* `--only words` takes the files whose path contains the words, `--all` also lists the errors that the base has too.
* It runs three files at a time at most. Physics takes about 20 seconds, the engine the same, the game several minutes.
* It ends with 1 if something new was found. `WORK` is where the base and other things are kept (`/tmp/compile_check`).

Every run also looks at what C++ and Rust hand each other, with `shared.cpp`, a plugin for clang: all functions with C linkage, all tables
of functions (`XrRs...`), and what these take and return. A class with a copy constructor or a destructor, such as `shared_str` or
`CSound_UserDataPtr`, must not go by value: Visual Studio passes its address, and Rust takes that for the thing. This crashed the game at
the first sound of a creature in round 49. A result of up to 8 bytes must not have constructors or a base class either, because Visual
Studio does not return it in a register. The errors begin with `shared with Rust:`. Hand over a plain pointer instead, and say who owns
the thing if Rust keeps it. No test program can see the second kind, because g++ returns such results like Rust does. Members that Rust
never copies are listed at the top of `shared.cpp`. Without the two packages the run says that this is `NOT checked`.

Every run also compares what C++ and Rust hand each other: number, size and kind of all arguments and answers, and place, size and kind of every
member of the structs and tables these lead to. `layout.cpp`, a second plugin, writes down the C++ side while clang reads the files, and lays classes out
as Visual Studio does. Rust's side comes from rustdoc. Structs are paired by the functions that take them, else by the name in the comment in Rust.
A table with four fields too many had compiled, linked and passed all tests before. What differs ends the run with 1.

	./layout.py --read     # all files that name Rust, in about 90 seconds, without a base. Also lists the structs of C++ it found nothing for
	./layout.py            # the same with what was written down before, in 20 seconds

* Either side may know only the front of a class of the engine, and Rust may keep things behind the last member of C++. What has a name with
  `XrRs` must be whole, because C++ may have made it.
* Members of C++ named `m_rust`, `rest`, `counts`, `numbers`, `unused` or `spare` are room for Rust and are not compared.
* What differs on purpose stands in `layout_known.txt`, with the reason. Add a line only after having read both sides.
* If a file only names a struct, and another one describes a struct of the same name, they are not taken for the same.

`./projects.py` takes a few seconds and needs no compiler. It finds two things that only Visual Studio stops at or leaves
out: a file whose project entry names another precompiled header than the file includes, and a call to Rust that only a
variable outside of functions makes. The linker leaves such a file out of a static library if nobody asks for a name of it,
so round 45 stopped before its main menu. A registration needs a function that somebody calls by name.

`./unused.py xrGame` and `./reached.py xrGame` list functions that nothing reaches any more: the first within one project and in few
minutes, the second over the whole program, with methods in headers and with those that another project once called.

`./needed.py xrGame xrEngine --not GameObject.h` finds more than both: clang tells who needs whom, and it lists functions, classes, enums, typedefs,
variables and layout checks that nothing needs from what the program starts with, from what Rust asks C++ for, and from headers that are not looked at.
A class that is only pointed at keeps its name. `./clean_out.py` does the whole round: needed.py, macros, empty headers, and then the Rust that nobody calls.

`./packed.py` takes half a second and needs no compiler. The engine packs its vectors to single bytes, so in C++ a vector may lie right
behind a bool, where Rust leaves a gap, while the struct has the same size on both sides. On 2026-12-25 this emptied every list that scrolls,
the player's bag among them. It lists such members of structs that Rust shares; `alignas(4)` in front of the member repairs it.

## What it can not see

* A file with an error that both versions have is still read, but a line marked `NOT checked` means that clang stopped there.
* `--link` compares names over the given projects only. A name that the base did not need and that lives in another project is listed;
  give that project too. Names that Rust exports are recognised by their word standing anywhere in `rust/xr_rs/src`.
* Third-party code, the sizes of structs under Visual Studio's own library, and warnings.
* A few spellings that only Visual Studio takes are put differently before clang reads them (`SPELLINGS` and what follows it in
  `check.py`), and its headers `ppl.h` and `concurrent_*.h` are stand-ins in `win`. A stand-in can lack something: then the error is
  about the stand-in, so add what is missing.

Blocks in `#ifdef _MSC_VER` are not read, because clang has the headers of mingw here. To have one read, turn its
condition into `#if 1` for the run.

## Names for functions of C++ that Rust has

`python3 names.py <project> <header>` lists the names that Visual Studio gives to the functions and variables that a header declares.
They go into `for_cpp!`, `variables_for_cpp!` and `from_cpp!` of `rust/xr_rs/src/cpp.rs`. A header whose functions are Rust stands in `HEADERS`
of `names.py`, so that `check.py --link` compares what Rust has with what the headers say.
