// As the game has it.
#define XR_USE_RUST
#include "side_common.h"
// The level of this rig instead of the one of xrCDB/xr_area.h
extern "C" const void* rig_level_solid();
#define xr_rs_level_solid rig_level_solid
#include "gen/cpp/engine/side.inc"
#include "../wallmark/collision.inc"
Side* new_side_engine() { return new TheSide; }
extern "C" const void* rig_level_solid()
{
	const CDB::MODEL* model = g_pGameLevel ? g_pGameLevel->ObjectSpace.GetStaticModel() : nullptr;
	return model ? model->handle() : nullptr;
}
