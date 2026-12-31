// Test-rig stand-in for what the hit of a stalker includes.
#pragma once
#include "common.h"

struct Fmatrix { float m[16]; };
namespace MonsterSpace
{
	struct SRotation { float yaw, pitch, roll; };
	struct SBoneRotation { SRotation current, target; float speed; };
}
class CObject
{
public:
	u16 id = 0;
	virtual ~CObject() {}
	u16 ID() const { return id; }
};
struct CScriptGameObject {};
class CGameObject : public CObject
{
public:
	CScriptGameObject* lua_game_object() const { return nullptr; }
};
inline int who(const CObject* object) { return object ? object->ID() : -1; }

enum ECoreParams { dbgbullet };
namespace ALife
{
	enum EHitType { eHitTypeBurn, eHitTypeWound, eHitTypeFireWound };
	enum ERelationType { eRelationTypeFriend, eRelationTypeNeutral, eRelationTypeEnemy };
}
enum { eMentalStateDanger, BI_NONE = 0xffff };

struct CScriptHit;
struct SHit
{
	float power;
	Fvector dir;
	CObject* who;
	u16 boneID;
	ALife::EHitType hit_type;
	float armor_piercing;
	bool add_wound = false;
	float damage() const { return power; }
	const Fvector& direction() const { return dir; }
	const CObject* initiator() const { return who; }
	u16 bone() const { return boneID; }
	void ApplyScriptHit(CScriptHit*);
};
struct CScriptHit
{
	float power;
	Fvector dir;
	CScriptHit(const SHit* hit) : power(hit->power), dir(hit->dir) {}
};
inline void SHit::ApplyScriptHit(CScriptHit* hit) { power = hit->power, dir = hit->dir; }

struct SBoneProtections
{
	float armor, APScale, m_fHitFracNpc;
	float getBoneArmor(u16 bone) const { return bone % 3 ? armor * bone : 0.f; }
};

class CEntityAlive : public CGameObject
{
public:
	bool alive = true;
	bool g_Alive() const { return alive; }
};
struct CCoverPoint { Fvector place; const Fvector& position() const { return place; } };
struct CNotYetVisibleObject { const CGameObject* m_object; float m_value; u32 m_prev_time, m_update_time; };
struct CDangerCoverLocation { const CCoverPoint* cover; u32 since, lasts; float radius; CDangerCoverLocation(const CCoverPoint* c, u32 s, u32 l, float r) : cover(c), since(s), lasts(l), radius(r) {} };

struct RigNobody {};
struct IKinematics { virtual ~IKinematics() {} };
struct CInventoryItem { CInventoryItem& object() { return *this; } int ef_weapon_type() const { return 1; } };

class CAI_Stalker;
struct RigScriptError {};
// What scripts do when they are asked about a hit
bool rig_script(LPCSTR what, const CAI_Stalker* npc, float& power, Fvector& dir, u16 bone);
namespace luabind
{
	template <class R> struct functor
	{
		LPCSTR name;
		const CAI_Stalker* npc;
		R operator()(CScriptGameObject*, CScriptHit* hit, u16 bone) const { return R(rig_script(name, npc, hit->power, hit->dir, bone)); }
	};
}

struct RigMonster : CEntityAlive
{
	void Hit(SHit* hit)
	{
		note("is hit with %.9g by %d into %d, kind %d, wound %d, piercing %.9g, from %.9g", hit->power, who(hit->who), hit->boneID, hit->hit_type,
			hit->add_wound, hit->armor_piercing, hit->dir.x);
	}
};
class CAI_Stalker : public RigMonster
{
public:
	typedef RigMonster inherited;
	// ---- the same in both engines ----
	bool is_wounded = false, is_critical = false, will_be_critical = false, is_invulnerable = false, sees = false, minds_cover = false,
		has_script = false, has_wound_script = false, has_chosen = false;
	int enemies = 0; // a bit for each
	const CCoverPoint* his_cover = nullptr;
	CInventoryItem* weapon = nullptr;
	SBoneProtections* m_boneHitProtection = nullptr;
	std::function<bool(SHit*)> m_hit_callback;
	struct { float rank_immunity = 1.f; } m_fight;
#define m_fRankImmunity m_fight.rank_immunity
	float m_power_fx_factor = 1.f;

	bool wounded() const { return is_wounded; }
	bool critically_wounded() const { return is_critical; }
	bool invulnerable() const { return is_invulnerable; }
	bool update_critical_wounded(u16 bone, float power)
	{
		note("weighs a wound of %d with %.9g", bone, power);
		return is_critical = will_be_critical;
	}
	void on_critical_wound_initiator(const CAI_Stalker* npc) { note("%d has wounded %d badly", ID(), npc->ID()); }
	ALife::ERelationType tfGetRelationType(const CEntityAlive* of) const { return enemies >> of->ID() & 1 ? ALife::eRelationTypeEnemy : ALife::eRelationTypeNeutral; }
	CInventoryItem* best_weapon()
	{
		if (!has_chosen)
			note("chooses a weapon");
		has_chosen = true;
		return weapon;
	}
	IKinematics* Visual() const { return nullptr; }

	// ---- his parts, all of which are himself here ----
	CAI_Stalker& movement() { return *this; }
	CAI_Stalker& memory() { return *this; }
	CAI_Stalker& visual() { return *this; }
	CAI_Stalker& hit() { return *this; }
	CAI_Stalker& brain() { return *this; }
	CAI_Stalker& animation() { return *this; }
	std::vector<int> script_animations() const { return {}; }
	void set_mental_state(int state) { note("feels like %d", state); }
	bool visible_now(const CEntityAlive*) const { return sees; }
	void add_not_yet_visible_object(const CNotYetVisibleObject& o) { note("expects %d, %.9g, %u, %u", who(o.m_object), o.m_value, o.m_prev_time, o.m_update_time); }
	void add_visible_object(const CObject* o, float delta) { note("sees %d for %.9g", who(o), delta); }
	bool affect_cover() const { return minds_cover; }
	void add(float amount, const Fvector& dir, const CObject* by, u16 bone) { note("remembers %.9g by %d into %d from %.9g", amount, who(by), bone, dir.x); }

	// ---- his squad ----
	void avoid(const CCoverPoint* cover, u32 lasts, float radius) { note("nobody takes the cover at %.9g for %u within %.9g", cover->position().x, lasts, radius); }
#ifdef XR_USE_RUST
	CAI_Stalker& agent_manager() { return *this; }
	const CCoverPoint* cover(const CAI_Stalker*) const { return his_cover; }
#else
	struct Squad
	{
		CAI_Stalker* npc;
		Squad& member() { return *this; }
		Squad& member(const CAI_Stalker*) { return *this; }
		Squad& location() { return *this; }
		const CCoverPoint* cover() const { return npc->his_cover; }
		void add(CDangerCoverLocation* place) { npc->avoid(place->cover, place->lasts, place->radius); R_ASSERT(place->since == Device.dwTimeGlobal); delete place; }
	};
	Squad agent_manager() { return {this}; }
#endif

	// ---- the scripts ----
	template <class R> bool functor(LPCSTR name, ::luabind::functor<R>& f) const
	{
		f = {name, this};
		return strstr(name, "Critically") ? has_wound_script : has_script;
	}
	void Hit(SHit* hit);
};
extern CAI_Stalker* rig_hit_one;
struct RigAi { CAI_Stalker& script_engine() const { return *rig_hit_one; } };
inline RigAi ai() { return {}; }

namespace xr_rs_voices
{
	enum class Occasion { Hit };
	struct About { const CEntityAlive* hitter = nullptr; };
	inline bool say(CAI_Stalker& npc, Occasion, const About& about) { note("cries out for %d", who(about.hitter)); return true; }
}

#ifdef XR_USE_RUST
// What he knows himself is asked from Rust in the engine, which other rigs play. Here these stand-ins answer.
struct xr_rs_stalker_himself { CAI_Stalker* npc; };
namespace xr_rs_stalker
{
	struct Himself
	{
		xr_rs_stalker_himself own;
		struct { void finish() const {} } call;
		explicit Himself(CAI_Stalker& npc) : own{&npc} {}
	};
}
#define xr_rs_stalker_feel_hit rig_feel_hit
#endif
