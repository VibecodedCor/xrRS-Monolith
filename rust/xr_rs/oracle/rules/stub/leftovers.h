// Test-rig stand-in for what small rules of the game include: a player with a weapon and a body, and a
// creature that turns.
#pragma once
#include "common.h"
#include "_angles_excerpt.h"

namespace ALife { typedef u64 _TIME_ID; }

// ---- the crosshair ----
struct CWeapon
{
	virtual ~CWeapon() {}
};
struct LeftoverInventory { CWeapon* item = nullptr; CWeapon* ActiveItem() const { return item; } };

class CActor
{
public:
	virtual ~CActor() {}
	LeftoverInventory bag;
	LeftoverInventory& inventory() { return bag; }
};
struct LeftoverLevel { CActor* entity = nullptr; CActor* CurrentEntity() const { return entity; } };
LeftoverLevel& Level();

// ---- creatures ----
struct SRotation { float yaw, pitch, roll; };
namespace MonsterSpace { struct SBoneRotation { SRotation current, target; float speed; }; }
using MonsterSpace::SBoneRotation;
struct LeftoverMovement
{
	SBoneRotation m_body, head;
	const SBoneRotation& body_orientation() const { return m_body; }
	const SBoneRotation& head_orientation() const { return head; }
};
class CGameObject
{
public:
	virtual ~CGameObject() {}
	shared_str cNameSect() const { return "somebody"; }
};
class CCustomMonster : public CGameObject
{
public:
	LeftoverMovement moves;
	struct Place { Fvector c; void setHPB(float, float, float) {} } place = {};
	struct { float o_model; SRotation o_torso; } NET_Last = {};
	LeftoverMovement& movement() { return moves; }
	bool animation_movement_controlled() const { return false; }
	float get_custom_pitch_speed(float speed) const { return speed * .7f; }
	Place& XFORM() { return place; }
	Fvector& Position() { return place.c; }
	void mk_rotation(Fvector& dir, SRotation& R); // before Rust
	void Exec_Look(float dt);
};namespace ScriptStorage { enum { eLuaMessageTypeError }; }
struct LeftoverEngine { void script_log(int, LPCSTR s) { note("%s", s); } };
struct LeftoverAi { LeftoverEngine engine; LeftoverEngine& script_engine() { return engine; } };
LeftoverAi& ai();
template <class... A> std::string make_string(LPCSTR format, A... a) { char s[256]; snprintf(s, 256, format, a...); return s; }

