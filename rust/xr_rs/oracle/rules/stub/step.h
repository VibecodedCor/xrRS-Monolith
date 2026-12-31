// Test-rig stand-in for what footsteps include. Sounds, dust and what scripts are asked are written down.
#pragma once
#define RIG_CONFIG_EXTRA \
	std::vector<std::pair<std::string, std::string>> steps; \
	bool r_line(LPCSTR, u32 i, LPCSTR* name, LPCSTR* value) const \
	{ if (i >= steps.size()) return false; *name = steps[i].first.c_str(); *value = steps[i].second.c_str(); return true; }
#include "skeleton.h"
#define _BCL
#define luabind rig_luabind

#include "_animation_motion.h"
struct CBlend { float timeTotal, speed; BOOL stop_at_end; };
struct IKinematicsAnimated : IKinematics
{
	std::map<std::string, MotionID> motions;
	MotionID ID_Cycle_Safe(LPCSTR n) const { const auto i = motions.find(n); return i == motions.end() ? MotionID() : i->second; }
};
enum { sm_2D = 2 };
struct ref_sound
{
	int number;
	void play_no_feedback(CObject* o, u32 flags, float, Fvector* p, float* volume)
	{
		note("step %d of %d flags %d at %08x %08x %08x volume %08x", number, o->ID(), flags, HX3(*p), hx(*volume));
	}
};
struct SGameMtl { shared_str m_Name; };
struct SGameMtlPair
{
	int ground;
	xr_vector<ref_sound> StepSounds;
	xr_vector<shared_str> CollideParticles;
	int GetMtl1() const { return ground; }
};
struct RigGrounds { SGameMtl* GetMaterialByID(int); };
extern RigGrounds GMLib;

struct RigLegs { void PlayLegs(CBlend*) { note("legs"); } };
struct RigUnderFoot { SGameMtlPair* pair; SGameMtlPair* get_current_pair() { note("looks at the ground"); return pair; } };
class CGameObject : public CObject
{
public:
	void FootStepCallback(float power, bool plays, bool ground, bool hud) { note("callback %08x %d %d %d", hx(power), plays, ground, hud); }
};
class CEntityAlive : public CGameObject
{
public:
	RigLegs* legs = nullptr;
	RigUnderFoot under{};
	RigLegs* character_ik_controller() { return legs; }
	RigUnderFoot& material() { return under; }
};
bool script_says(LPCSTR ground, float power, bool hud);
namespace rig_luabind { template <class R> struct functor { R operator()(LPCSTR a, float b, bool c) { return script_says(a, b, c); } }; }
struct RigEngine
{
	bool there = true;
	RigEngine& script_engine() { return *this; }
	template <class F> bool functor(LPCSTR, F&) { return there; }
};
RigEngine& ai();

class CParticlesObject
{
public:
	std::string name;
	void UpdateParent(const Fmatrix& m, const Fvector&) { note("dust %s", name.c_str()); note_place("dust", m); }
};
namespace Particles { namespace Details { inline intrusive_ptr<CParticlesObject> Create(LPCSTR name, BOOL) { return new CParticlesObject{name}; } } }
struct IGame_Persistent { std::vector<intrusive_ptr<CParticlesObject>> ps_needtoplay; };
IGame_Persistent& GamePersistent();
namespace Particles::Details
{
	inline void Show(LPCSTR name, const Fmatrix& place, bool ends = true, bool at_once = false)
	{
		const auto p = Create(name, ends);
		p->UpdateParent(place, Fvector().set(0, 0, 0));
		GamePersistent().ps_needtoplay.push_back(p);
	}
}
