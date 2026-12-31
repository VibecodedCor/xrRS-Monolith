// The islands' C++ as it was: in the class itself, with names that end with Cpp, and here. The functions without that are
// what the game has now.
#include "PHIsland.h"
#include "physics.h"
#include "ph_valid_ode.h"
#include "old_functions.h"

extern "C"
{
	void xr_rs_ph_island_init(CPHIsland* island);
	CPHIsland* xr_rs_ph_island_active(CPHIsland* island);
	void xr_rs_ph_island_merge(CPHIsland* island, CPHIsland* other);
	void xr_rs_ph_island_unmerge(CPHIsland* island);
	void xr_rs_ph_island_body(CPHIsland* island, dxBody* body, bool adds);
	void xr_rs_ph_island_joint(CPHIsland* island, dxJoint* joint, bool adds);
	void xr_rs_ph_island_connect(CPHIsland* island, dxJoint* joint);
	void xr_rs_ph_island_step(CPHIsland* island, float step);
	void xr_rs_ph_island_repair(CPHIsland* island);
}
CPHIsland* CPHIsland::DActiveIsland() { return xr_rs_ph_island_active(this); }
void CPHIsland::Merge(CPHIsland* island) { xr_rs_ph_island_merge(this, island); }
void CPHIsland::Unmerge() { xr_rs_ph_island_unmerge(this); }
void CPHIsland::Init() { xr_rs_ph_island_init(this); }
void CPHIsland::AddBody(dxBody* body) { xr_rs_ph_island_body(this, body, true); }
void CPHIsland::RemoveBody(dxBody* body) { xr_rs_ph_island_body(this, body, false); }
void CPHIsland::AddJoint(dxJoint* joint) { xr_rs_ph_island_joint(this, joint, true); }
void CPHIsland::RemoveJoint(dxJoint* joint) { xr_rs_ph_island_joint(this, joint, false); }
void CPHIsland::ConnectJoint(dxJoint* joint) { xr_rs_ph_island_connect(this, joint); }
void CPHIsland::Step(dReal step) { xr_rs_ph_island_step(this, step); }
void CPHIsland::Repair() { xr_rs_ph_island_repair(this); }
