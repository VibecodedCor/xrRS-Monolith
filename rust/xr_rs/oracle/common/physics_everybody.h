// Doing something in the middle of a step of the physics, and hearing of shells that go. The old world had a callback of the
// game for that. In Rust the pushes that wait take that place, and rigs are told by xr_rs_ph_rig_tell.
#pragma once
#ifdef THEN
typedef IPHWorldUpdateCallbck RigEverybody;
#define TELL_EVERYBODY(it) ph_world->set_update_callback(it)
#else
struct RigEverybody
{
	virtual void update_step() = 0;
	virtual void phys_shell_relcase(CPhysicsShell* s) = 0;
};
extern "C" void xr_rs_ph_rig_tell(void (*steps)(), void (*goes)(CPhysicsShell* s));
static RigEverybody* rig_everybody;
#define TELL_EVERYBODY(it) (rig_everybody = it, xr_rs_ph_rig_tell([] { rig_everybody->update_step(); }, [](CPhysicsShell* s) { rig_everybody->phys_shell_relcase(s); }))
#endif
