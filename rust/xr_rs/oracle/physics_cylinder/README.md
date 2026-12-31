# Test rig for the cylinder colliders

Compares `rust/xr_rs/src/physics/cylinder.rs` with the colliders that the engine had in
`src/xrPhysics/dcylinder/dCylinder.cpp`, bit for bit. They are only in the history of the repository now (`8b49064a`).

    ./run.sh [millions of pairs per seed] [first seed] [seeds]
    ./mistakes.sh [text of a line in its list]

Needs Linux (or WSL) with `g++` 12 or later and `cargo`. Nothing here is part of the game build.

- `dCylinder.cpp` is compiled as it was, and Rust is called through `leaves`. How the game gets there is tested in
  `../physics_ode_spaces` and `../physics_world`. The maths and ODE headers are the engine's too. Behind the ODE functions are small stand-ins.
- A random cylinder meets a random sphere, box, cylinder, plane or ray. The contacts must be the
  same, and nothing else may be written. The box around a cylinder is compared as well.
- Four kinds of input: ordinary numbers, a grid with exact ties, the same with tiny errors, and
  numbers with infinities, NaN and denormals among them. Half of the runs flush denormals to zero.
- `mistakes.sh` plants mistakes in the Rust code one at a time and expects each to be noticed.
- "directions" in the output counts which of the directions tried had the least overlap.

NaN is the same as any other NaN: its bits depend on the compiler. When every direction gives NaN,
C++ returns a normal it never set. The rig has g++ set such variables to 0, and so does Rust.

Known limit: g++ stands in for Microsoft's compiler.
