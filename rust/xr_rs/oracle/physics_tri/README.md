# Test rig for the triangle collider

Compares `rust/xr_rs/src/physics/tri_collider.rs` with the collider that the engine had in
`src/xrPhysics/tri-colliderknoopc`, bit for bit. That is only in the history of the repository now (`8b49064a`).

    ./run.sh [scenes] [first seed] [seeds]
    ./mistakes.sh [text of a line in its list]

Needs Linux (or WSL) with `g++` and `cargo`. Nothing here is part of the game build.

- `side_cpp.cpp` is the old collider, whole. `side_rust.cpp` calls the one in Rust through `leaves`, and does what
  `src/physics/shapes.rs` does for it in the game: that is tested in `../physics_world`. `build.sh` lists the three
  spellings only Microsoft's compiler accepts. The maths and ODE headers are the engine's too. Behind the ODE functions, the
  level look-up and the materials there are small stand-ins (`main.cpp`, `stub/stdafx.h`).
- Every scene has a random level and four shapes that move over it for twelve steps, sometimes with
  a jump, a turn or a forgotten last position. After every step both sides must have the same
  contacts (also the ones written but not counted), the same calls of the contact callback in the
  same state, the same memory in the shape's user data and the same marks on the triangles.
- Three kinds of input: ordinary numbers, a grid with exact ties, and numbers with infinities, NaN
  and denormals among them. Every other scene runs with denormals flushed to zero.
- `mistakes.sh` plants mistakes in the Rust code one at a time and expects each to be noticed.

NaN is the same as any other NaN: its bits depend on the compiler.

Known limit: g++ stands in for Microsoft's compiler.
