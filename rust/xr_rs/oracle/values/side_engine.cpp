// As the game has it.
#include "scene.h"
#define XR_USE_RUST
#include "xrCDB/xr_rs_check.h"
namespace engine
{
#include "gen/cpp/engine/side.inc"
}
Side* new_side_engine() { return new engine::TheSide(); }

CoreStub Core = {""};
void xr_rs_add_exit_report(void (*)()) {}
