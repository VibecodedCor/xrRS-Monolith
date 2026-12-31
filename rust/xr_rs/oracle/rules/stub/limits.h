// Test-rig stand-in for what the limits of NPCs include: zones on the level and in A-Life, and a level of cells one
// meter wide. What is closed and what is sent is written down.
#pragma once
#include "common.h"
template <class T> struct _quaternion;
struct Fvector4 { float x, y, z, w; };
typedef unsigned char BYTE;
#define PI_MUL_4 12.5663706143591729538505735331180f
#pragma pack(push, 1) // as in vector.h
#include "_matrix.h"
#include "_sphere.h"
#pragma pack(pop)

#define START_PROFILE(...) {
#define STOP_PROFILE }
#define PROF_CAT(x) 0
#define smart_cast dynamic_cast
#define xr_strcat(to, size, from) strncat(to, from, (size) - 1 - strlen(to))
typedef char string4096[4096];
namespace xray { struct noncopyable {}; }
namespace ALife { typedef u16 _OBJECT_ID; }
namespace RestrictionSpace { enum ERestrictorTypes : u32 { eRestrictorTypeNone, eRestrictorTypeIn, eRestrictorTypeOut }; }

struct CSE_Abstract
{
	virtual ~CSE_Abstract() {}
	u16 ID = 0;
	u16 m_tGraphID = 0;
	std::string name;
	LPCSTR name_replace() const { return name.c_str(); }
};
struct CSE_ALifeDynamicObject : CSE_Abstract {};
struct CSE_ALifeMonsterAbstract : CSE_ALifeDynamicObject
{
	shared_str m_out_space_restrictors, m_in_space_restrictors;
	xr_vector<ALife::_OBJECT_ID> m_dynamic_out_restrictions, m_dynamic_in_restrictions;
};
struct NET_Packet { std::string sent; void w(const void* p, u32 n) { for (u32 i = 0; i < n; ++i) sent += " " + std::to_string(((const u8*)p)[i]); } };
enum { GE_ADD_RESTRICTION = 1, GE_REMOVE_RESTRICTION, GE_REMOVE_ALL_RESTRICTIONS };
class CObject
{
public:
	u16 id = 0;
	shared_str name;
	u16 ID() const { return id; }
	const shared_str& cName() const { return name; }
	void u_EventGen(NET_Packet&, u32 what, u16 whom) { note("  event %u for %u", what, whom); }
};
struct CCustomMonster : CObject { void on_restrictions_change(); };

struct xr_rs_zone_set;
struct xr_rs_level;
#ifdef XR_USE_RUST
struct xr_rs_cover_list;
struct xr_rs_nav_level;
struct xr_rs_nav_game;
#include "xr_rs_ways.h"
#else // what this C++ needs of it
extern "C" {
	xr_rs_zone_set* xr_rs_zones_open();
	void xr_rs_zones_restrict(const xr_rs_zone_set* zones, u32 now, u16 npc, LPCSTR within, LPCSTR without);
	void xr_rs_zones_forget(const xr_rs_zone_set* zones, u32 now, u16 npc);
	void xr_rs_zones_change(const xr_rs_zone_set* zones, u32 now, u16 npc, const LPCSTR* add, const LPCSTR* remove);
	u32 xr_rs_zones_names(const xr_rs_zone_set* zones, u32 which, u16 npc, char* out, u32 size);
}
#endif

extern "C" { // the engine has no level of its own any more, only that which is played
	xr_rs_level* xr_rs_level_open(const void* file, size_t size, void (*note)(u32 kind, const Fvector* position), u32* problem);
	u32* xr_rs_level_mask(const xr_rs_level* level);
}

// Who minds which zones is asked in Rust. Where borders are has its own rig, ../navigation.
struct RigManager
{
	xr_rs_zone_set* zones = xr_rs_zones_open();
	bool is_allowed = true; // everywhere, or nowhere
	bool is_closed = false;
	shared_str names(u32 which, u16 id) const { char all[4096]; return xr_rs_zones_names(zones, which, id, all, sizeof(all)) < sizeof(all) ? all : "too long"; }
	void restrict(u16 id, LPCSTR o, LPCSTR i) { xr_rs_zones_restrict(zones, Device.dwTimeGlobal, id, o, i); }
	void unrestrict(u16 id) { xr_rs_zones_forget(zones, Device.dwTimeGlobal, id); }
	void add_restrictions(u16 id, LPCSTR o, LPCSTR i) { const LPCSTR all[] = {o, i}; xr_rs_zones_change(zones, Device.dwTimeGlobal, id, all, nullptr); }
	void remove_restrictions(u16 id, LPCSTR o, LPCSTR i) { const LPCSTR all[] = {o, i}; xr_rs_zones_change(zones, Device.dwTimeGlobal, id, nullptr, all); }
	shared_str out_restrictions(u16 id) const { return names(0, id); }
	shared_str in_restrictions(u16 id) const { return names(1, id); }
	shared_str base_out_restrictions(u16 id) const { return names(2, id); }
	shared_str base_in_restrictions(u16 id) const { return names(3, id); }
	bool accessible(u16, const Fsphere&) const { return is_allowed; }
	bool accessible(u16, u32, float) const { return is_allowed; }
	u32 accessible_nearest(u16, const Fvector& p, Fvector& r) const { r = p; return 1; }
	void remove_border(u16) { is_closed = false; }
#ifdef XR_USE_RUST
	void add_restrictions(u16 id, const shared_str& o, const shared_str& i) { add_restrictions(id, *o, *i); }
	void remove_restrictions(u16 id, const shared_str& o, const shared_str& i) { remove_restrictions(id, *o, *i); }
	void welcome(u16 id, const shared_str& o, const shared_str& i, const xr_rs_zone_list (&more)[2]) { const LPCSTR all[] = {*o, *i}; xr_rs_zones_welcome(zones, Device.dwTimeGlobal, id, all, more); }
	void mind(u16 id, const xr_rs_zone_list (&lists)[2], bool starts, void* ctx, void (*tell)(void*, u16, u32)) { xr_rs_zones_mind(zones, Device.dwTimeGlobal, id, lists, starts, ctx, tell); }
	template <class Where> void add_border(u16, const Where&) { is_closed = is_allowed; }
#else
	template <class... Where> void add_border(u16, const Where&...) { is_closed = true; }
#endif
};
typedef RigManager CSpaceRestrictionManager;
struct CLevel
{
	RigManager manager;
	struct RigObjects { std::map<u16, CObject*> all; CObject* net_Find(u16 i) const { auto f = all.find(i); return f == all.end() ? nullptr : f->second; } } Objects;
	RigManager& space_restriction_manager() { return manager; }
	void Send(const NET_Packet& p, u32) { note("  sent%s", p.sent.c_str()); show(); }
	void show() const { for (u32 i = 0; i < 4; ++i) note("  %u: %s", i, *manager.names(i, 5)); }
};
CLevel& Level();
inline u32 net_flags(int, int) { return 0; }

class CLevelGraph
{
public:
	xr_rs_level* m_level; // 16 cells to a side
	u32* m_mask;
	CLevelGraph();
	const xr_rs_level* rust_level() const { return m_level; }
	u32 level_id() const { return 1; }
	bool valid_vertex_id(u32 i) const { return i < 256; }
	u32 vertex(u32 i) const { return i; }
	bool inside(u32 i, const Fvector& p) const { return u32(p.x + .5f) == i % 16 && u32(p.z + .5f) == i / 16; } // places of cells are their middles
	void set_mask_no_check(u32 i) { m_mask[i / 32] &= ~(1u << i % 32); }
	void clear_mask_no_check(const xr_vector<u32>& all) { for (u32 i : all) m_mask[i / 32] |= 1u << i % 32; }
};
struct RigCrossing { u32 level; u32 level_id() const { return level; } };
struct CAI_Space
{
	CLevelGraph level;
	struct RigGame { RigCrossing all[4] = {{1}, {2}, {1}, {3}}; const RigCrossing* vertex(u32 i) const { return &all[i]; } } game;
	struct RigALife
	{
		std::map<u16, CSE_ALifeDynamicObject*> all;
		const RigALife& objects() const { return *this; }
		CSE_ALifeDynamicObject* object(u16 i) const { auto f = all.find(i); return f == all.end() ? nullptr : f->second; }
	} life;
	bool has_life = true;
	CLevelGraph& level_graph() { return level; }
	RigGame& game_graph() { return game; }
	RigALife& alife() { return life; }
	RigALife* get_alife() { return has_life ? &life : nullptr; }
};
CAI_Space& ai();
class obstacles_query { public: typedef xr_vector<u32> AREA; AREA cells; const AREA& area() const { return cells; } };

#ifdef XR_USE_RUST
// What it does itself has its own rig, ../steering
class stalker_movement_manager_obstacles
{
public:
	struct Cells { const u32* cells; u32 count; };
	const obstacles_query& standing;
	const obstacles_query& moving;
	mutable xr_vector<u32> all;
	stalker_movement_manager_obstacles(const obstacles_query& s, const obstacles_query& m) : standing(s), moving(m) {}
	Cells avoided_cells() const
	{
		all = standing.cells;
		for (u32 cell : moving.cells) all.push_back(cell);
		return {all.data(), u32(all.size())};
	}
	void close_cells(const Cells& c, u32 from, u32 to) const { xr_rs_level_close_cells(ai().level_graph().rust_level(), c.cells, c.count, from, to); }
	void open_cells(const Cells& c) const { xr_rs_level_open_cells(ai().level_graph().rust_level(), c.cells, c.count); }
};
#endif
