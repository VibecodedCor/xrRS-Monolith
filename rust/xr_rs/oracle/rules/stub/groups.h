// Test-rig stand-in for what groups include: people who are alive or not, and the parts of a mind that a group
// shares. What is shared and thought about is written down.
#pragma once
#include "common.h"

#define itoa(n, s, base) sprintf(s, "%u", n)
#define PROF_EVENT(...)
#define PROF_CAT(x) 0
template <class T> void delete_data(T& list) { for (auto& i : list) xr_delete(i); }
struct CObject { virtual ~CObject() {} u16 id = 0; u16 ID() const { return id; } shared_str cName() const { return "someone"; } };
namespace MemorySpace { struct CVisibleObject {}; struct CSoundObject {}; struct CHitObject {}; }
#ifdef XR_USE_RUST
// All that a group knows is one thing of Rust's
struct xr_rs_npc_squad {};
struct CNpcMind { static int fields() { return 0; } };
inline xr_rs_npc_squad* xr_rs_npc_squad_new(int) { return new xr_rs_npc_squad(); }
inline void xr_rs_npc_squad_free(xr_rs_npc_squad* s) { delete s; }
struct RigShared
{
	const void* with[3] = {};
	void set_squad_objects(xr_rs_npc_squad* s) { with[0] = with[1] = with[2] = s; }
};
#else
struct RigShared
{
	const void* with[3] = {};
	void set_squad_objects(xr_vector<MemorySpace::CVisibleObject>* l) { with[0] = l; }
	void set_squad_objects(xr_vector<MemorySpace::CSoundObject>* l) { with[1] = l; }
	void set_squad_objects(xr_vector<MemorySpace::CHitObject>* l) { with[2] = l; }
	void set_squad_objects(int) { with[0] = with[1] = with[2] = nullptr; }
};
#endif
struct RigMemory
{
	RigShared a, b, c;
	RigShared& visual() { return a; }
	RigShared& sound() { return b; }
	RigShared& hit() { return c; }
#ifdef XR_USE_RUST
	void set_squad_objects(xr_rs_npc_squad* s) { a.set_squad_objects(s), b.set_squad_objects(s), c.set_squad_objects(s); }
#endif
};
struct CEntity : CObject { bool is_alive = true; int g_Alive() const { return is_alive; } };
struct CCustomMonster : CEntity
{
	RigMemory mind;
	RigMemory& memory() { return mind; }
};
struct CAI_Stalker : CCustomMonster {};

// ---- stalkers who think together ----
struct xr_rs_npc_squad;
class CAgentManager : public RigShared
{
public:
	std::vector<CAI_Stalker*> all;
	CAgentManager() {}
#ifdef XR_USE_RUST
	explicit CAgentManager(xr_rs_npc_squad* lists) { set_squad_objects(lists); }
#endif
	// The parts that it had
	CAgentManager& member() { return *this; }
	CAgentManager& memory() { return *this; }
	auto& members() { return all; }
	u32 member_count() const { return all.size(); }
	void add(CEntity* e) { if (auto* s = dynamic_cast<CAI_Stalker*>(e)) all.push_back(s); }
	void remove(CEntity* e) { all.erase(std::remove(all.begin(), all.end(), e), all.end()); }
};
