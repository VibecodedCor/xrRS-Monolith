# Test rig for whole worlds of physics

Lets the C++ of `PHWorld`, `PHObject`, `PHIsland`, `PHCollideValidator`, `PHMoveStorage`, `Geometry`, `PHGeometryOwner` and `Physics` as it was at `8b49064a`, on ODE's own C++, and
what the game has now (`rust/xr_rs/src/physics/world.rs`, `objects.rs`, `islands.rs`, `contacts.rs`, `geometry.rs` behind their C++ faces) do the same to a
world of objects, and compares every number after each act, bit for bit.

    ./run.sh [thousands of worlds per seed] [first seed] [seeds]
    ./mistakes.sh [text of a line in its list, such as frame:]

Needs Linux (or WSL) with `g++` 12 or later and `cargo`. Nothing here is part of the game build.

- `side.cpp` is compiled twice, once for each version of xrPhysics. Its objects have bodies, shapes, materials and callbacks, and do things to
  others from inside of a step: wake them, freeze them, take them away. Between steps their shapes get other sizes, places, masses and
  callbacks, go from one part to another, break off and come back.
- The search for objects near by is made up (`stub/`). Bodies, shapes, cylinders, joints and the steppers are the real ones of both sides, and
  so are the colliders of the level (`colliders.cpp` has the old ones). The level is 512 triangles of all materials, flat, hilly or with steps.
  Both sides find its triangles with the search in Rust, for their order counts, and that search has its own test in `../cdb`.
- The quick stepper puts its rows in a random order. Both sides get the same one (`same_shuffle` in `../physics_ode/rig.h`).
- `mistakes.sh` plants mistakes in the Rust code one at a time and expects each to be noticed.

Known limits:

- g++ stands in for Microsoft's compiler.
- No callback takes itself off its shape while it runs: the C++ then reads memory that it has just freed. Rust goes on with the next one.
- No object puts itself to sleep before its own step (`PhTune`): the C++ then steps an island that is still merged and crashes. The game never does that.
- What `CPHElement` does with the shapes of a part when an object breaks is copied into `side.cpp` for the C++ side.
- An object that steps alone frees the others that its box has met, but not those that only the way of a fast shape has met. They stay merged
  with it, and a later step reads memory that is not its own. Rust does the same and stops there. The rig frees them all.
