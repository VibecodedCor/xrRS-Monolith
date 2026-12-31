# Rig for skeletons

Compares `src/graphics/skeleton.rs` and `skeleton/body.rs`, behind the thin `src/Layers/xrRender/SkeletonCustom.cpp`, with the old C++.

- The program writes files with bones: a tree in any order, names in either case, old and new versions of the joints; now and then
  a chunk is missing, packed or cut off, a name comes twice, there are two roots, a parent that is not there, bones in a circle, or
  more than 64 of them. Both sides read each file; everything about the bones is compared, and
  whether the thing may break.
- Then it finds bones by name, hides and shows some, asks for the pose before anything moves, copies poses between two models,
  and sorts out the parts that are left to draw. After each step all matrices and masks are compared.
- The old C++ is that of `d96e02ba`, taken from git (`../common/skeletons.sh`). Today's is in the working tree.
- With `threads` at the end one thread hides and shows bones, one sorts the parts and one goes through those that are drawn: no part
  may be missing or in the wrong list afterwards, and none may be null meanwhile.
- `mistakes.sh` puts one mistake at a time into a copy of the Rust and expects the rig to fail.

## Known limits

- Where the old C++ reads past the end of the file there is nothing to compare with. Rust only has to survive it.
- If a name comes twice, the old game finds one or the other, depending on the sorting. The rig sorts so that the first counts, as in Rust.
- With bones in a circle the old game never comes back when one of them is hidden, and stops. Such files are only read here.
- Parts of the model are stand-ins that know their bones; reading them is tested in `oracle/verts`, their triangles in `oracle/skin`.
- Old files have no friction. The old game then leaves whatever was in memory; Rust says 0, and the rig puts 0 there for the C++.
