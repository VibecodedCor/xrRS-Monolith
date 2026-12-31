# What the rigs of the physics compare is what moves things, in Rust as it is now. What makes the objects in the game is in Rust too since
# 2026-12-31 (physics/owned.rs, people.rs, making.rs, the_world.rs). The rigs keep the last C++ that did, with the rest of the engine of that time, in
# $LAST. They source this after ../physics_ode/common.sh.
LAST=$PWD/$G/last
mkdir "$LAST"
git -C "$SRC" archive e5cbaf820 xrPhysics xrGame xrServerEntities xrEngine xrCDB xrCore Include | tar -x -C "$LAST"
# Rust asks no more whether what hangs on a bone stops the camera.
sed -i '/stops_camera/d; s/sizeof(XrRsPhHolders) == 17/sizeof(XrRsPhHolders) == 16/' "$LAST/xrPhysics/xr_rs_ph_holders.h"
