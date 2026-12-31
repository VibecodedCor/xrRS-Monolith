// Test-rig stand-in for what reads profiles and characters and gives them to people: files that are texts of the rig, scripts that
// the rig plays, an A-Life that knows who is somebody, and objects with a character.
#pragma once
#define RIG_WHOLE_TEXTS
struct XrRsConfig;
// The settings and other files have sections with lines too, here as the original reads them.
#define RIG_CONFIG_EXTRA \
	struct Item { shared_str first; }; \
	typedef xr_vector<Item>::const_iterator SectCIt; \
	struct Sect { xr_vector<Item> Data; }; \
	mutable std::map<std::string, Sect> parts; \
	const XrRsConfig* rust_side = nullptr; \
	const XrRsConfig* rust() const { return rust_side; } \
	bool section_exist(LPCSTR s) const { return parts.count(s) != 0; } \
	u32 line_count(LPCSTR s) const { return u32(parts.at(s).Data.size()); } \
	Sect& r_section(LPCSTR s) const { if (!section_exist(s)) rig_fail(s); return parts.at(s); }
#include "common.h"
#include <memory>
#include <unordered_map>

inline s32 _abs(s32 x) { return (x >= 0) ? x : s32(-x); }
#define NULL 0
#define THROW(e) R_ASSERT(e)
#define R_ASSERT3(e, ...) R_ASSERT(e)
#define R_ASSERT4(e, ...) R_ASSERT(e)
#define DEBUG_INFO 0
typedef std::string xr_string;
typedef char string_path[520];
typedef char string256[256];
typedef char string1024[1024];
typedef char string4096[4096];
inline char* xr_strdup(LPCSTR s) { return strdup(s); }
inline void xr_strlwr(char* s) { for (; *s; ++s) *s = char(tolower(*s)); }
template <class T> void xr_free(T*& p) { free(p); p = nullptr; }
template <class A, class B> std::pair<A, B> mk_pair(const A& a, const B& b) { return {a, b}; }
inline void Log(LPCSTR, int) {}
struct RigDebug { template <class... A> void fatal(A...) { rig_fail("a mistake in the file"); } };
extern RigDebug Debug;
template <class T> void delete_data(T*& p) { xr_delete(p); }
template <class T> void delete_data(xr_vector<T*>& all) { for (T*& p : all) xr_delete(p); }
namespace std { template <> struct hash<shared_str> { size_t operator()(const shared_str& s) const { return size_t(s._get()); } }; }
template <class K, class V> using xr_unordered_map = std::unordered_map<K, V>;
class IReader { public: void r_stringZ(shared_str&) {} };
class NET_Packet { public: void w_stringZ(const shared_str&) {} };
typedef char string16[16];
typedef char string64[64];
typedef char string512[512];
inline LPSTR itoa(int v, char* d, int) { sprintf(d, "%d", v); return d; }
struct CSE_ALifeTraderAbstract;
struct CTimer { void Start() {} };
typedef xr_vector<shared_str> DIALOG_ID_VECTOR;
class CStringTable { public: shared_str translate(const shared_str& s) { return (xr_string("<") + *s + ">").c_str(); } };

// As Microsoft's: too large a number is the largest
extern "C" { int xr_rs_atoi(LPCSTR); double xr_rs_atof(LPCSTR); }
#define atoi xr_rs_atoi
#define atof xr_rs_atof
#include "xrXMLParser.h"
class CUIXml : public CXml {};

// ---- communities, ranks, reputations ----
struct CHARACTER_COMMUNITY
{
	int i = -1;
	void set(int n) { i = n; }
	void set(const shared_str& s)
	{
		i = -1;
		for (int k = 0; k < 4; ++k)
			if (!strcmp(*s, names[k]))
				i = k;
	}
	int index() const { return i; }
	u8 team() const { return u8(i + 5); }
	LPCSTR id() const { return names[i]; }
	static float sympathy(int k) { return k < 0 ? 0.f : float(k) / 4.f; }
	static LPCSTR const names[4];
};
struct xr_rs_people;
extern xr_rs_people* g_people; // the same communities for Rust
template <int> struct RigLevel { int v = 0; void set(int n) { v = n; } int value() const { return v; } };
typedef RigLevel<0> CHARACTER_RANK;
typedef RigLevel<1> CHARACTER_REPUTATION;

// ---- scripts ----
enum { LUA_TNIL, LUA_TBOOLEAN, LUA_TNUMBER = 3, LUA_TSTRING, LUA_TTABLE };
struct lua_State;
namespace luabind
{
	class object
	{
	public:
		struct Value { int type = LUA_TNIL; std::string text; double number = 0; std::map<int, object> list; std::map<std::string, object> named; };
		std::shared_ptr<Value> v = std::make_shared<Value>();
		object() {}
		object(LPCSTR s) { if (s) v->type = LUA_TSTRING, v->text = s; }
		object(bool b) { v->type = LUA_TBOOLEAN, v->number = b; }
		object(int n) { v->type = LUA_TNUMBER, v->number = n; }
		object(u32 n) { v->type = LUA_TNUMBER, v->number = n; }
		object(float n) { v->type = LUA_TNUMBER, v->number = n; }
		int type() const { return v->type; }
		explicit operator bool() const { return v->type != LUA_TNIL; }
		object& operator[](int i) const { return v->list[i]; }
		object& operator[](LPCSTR name) const { return v->named[name]; }
		struct iterator
		{
			std::map<int, object>::iterator i;
			bool operator!=(const iterator& o) const { return i != o.i; }
			iterator& operator++() { ++i; return *this; }
			object operator*() const { return i->second; }
		};
		iterator begin() const { return {v->list.begin()}; }
		iterator end() const { return {v->list.end()}; }
	};
	inline object newtable(lua_State*) { object o; o.v->type = LUA_TTABLE; return o; }
	template <class T> T object_cast(const object& o)
	{
		if constexpr (std::is_same_v<T, LPCSTR>) { if (o.type() != LUA_TSTRING) rig_fail("no text"); return o.v->text.c_str(); }
		else { if (o.type() != (std::is_same_v<T, bool> ? LUA_TBOOLEAN : LUA_TNUMBER)) rig_fail("no number"); return T(o.v->number); }
	}
	template <class> struct functor { std::string name; object operator()(LPCSTR who, const object& table) const; };
	template <> object functor<object>::operator()(LPCSTR who, const object& table) const;
}
struct RigScripts
{
	bool functor(LPCSTR name, luabind::functor<luabind::object>& to);
	lua_State* lua() { return nullptr; }
};

// ---- A-Life ----
struct CSpecificCharacterRegistry
{
	std::map<shared_str, int> used;
	int* object(const shared_str& id, bool = false) { auto i = used.find(id); return i == used.end() ? nullptr : &i->second; }
	void remove(const shared_str& id, bool = false) { note("  %s is free", *id); used.erase(id); }
	void add(const shared_str& id, int v, bool = false) { note("  %s is somebody", *id); used[id] = v; }
};
struct CALifeSimulator
{
	CSpecificCharacterRegistry people;
	CALifeSimulator& registry() { return *this; }
	template <class T> T& get() { return people; }
};
struct RigAI
{
	RigScripts scripts;
	CALifeSimulator* sim = nullptr;
	RigScripts& script_engine() { return scripts; }
	CALifeSimulator* get_alife() { return sim; }
	CALifeSimulator& alife() { return *sim; }
};
RigAI& ai();

// ---- objects ----
template <class T, int N> struct svector
{
	T all[N];
	u32 count = 0;
	void resize(u32 n) { count = n; }
	T& operator[](u32 i) { return all[i]; }
};
#ifdef XR_USE_RUST
#include "terrain_place.h"
#include "xr_rs_entity_kinds.h"
namespace xr_rs_entity
{
	#define XR_RS_NUMBER(name) name,
	enum Kind : u8 { XR_RS_ENTITY_KINDS(XR_RS_NUMBER) ALifeGroupTemplate, KindCount };
	// Those that this has little of only have it at its place
	struct AbstractFields { LPSTR s_name_replace = nullptr; u8 m_kind = 0; u64 rest[23] = {}; };
	struct VisualFields { shared_str visual_name; u64 rest[3] = {}; };
	struct ALifeCreatureAbstractFields { float fHealth = 1.f; u16 m_killer_id = 0; u8 s_team = 0; u64 rest[15] = {}; };
	struct HumanPreferences;
	static_assert(sizeof(AbstractFields) == 200 && sizeof(VisualFields) == 40 && sizeof(ALifeCreatureAbstractFields) == 128, "fields.rs");
}
#include "_fields.h"
struct CInifile;
#include "_entity_game.h"
#define FIELDS(name) : xr_rs_entity::name##Fields
#define MORE_FIELDS(name) , xr_rs_entity::name##Fields
extern "C" void xr_rs_terrain_read(GameGraph::TERRAIN_VECTOR* to, const XrRsConfig* file, LPCSTR text);
extern "C" void xr_rs_terrain_add(GameGraph::TERRAIN_VECTOR* to, LPCSTR masks);
#else
#define FIELDS(name)
#define MORE_FIELDS(name)
namespace GameGraph
{
	typedef u8 _LOCATION_ID;
	enum { LOCATION_TYPE_COUNT = 4 };
	struct STerrainPlace { svector<_LOCATION_ID, LOCATION_TYPE_COUNT> tMask; };
	typedef xr_vector<STerrainPlace> TERRAIN_VECTOR;
}
void setup_location_types_line(GameGraph::TERRAIN_VECTOR&, LPCSTR);
void setup_location_types(GameGraph::TERRAIN_VECTOR&, RigConfig const*, LPCSTR);
#endif
xr_string TranslateName(LPCSTR);
struct CSE_Abstract FIELDS(Abstract) { virtual ~CSE_Abstract() {} };
struct CSE_Visual FIELDS(Visual) { std::string visual = "as before"; virtual ~CSE_Visual() {} void set_visual(LPCSTR s) { visual = s; } };
struct CSE_ALifeCreatureAbstract : virtual CSE_Abstract MORE_FIELDS(ALifeCreatureAbstract)
{
#ifndef XR_USE_RUST
	u8 s_team = 0;
#endif
};
struct CSE_ALifeMonsterAbstract : virtual CSE_Abstract MORE_FIELDS(Movement)
{
#ifndef XR_USE_RUST
	GameGraph::TERRAIN_VECTOR m_tpaTerrain;
#endif
};
struct CSE_ALifeTraderAbstract FIELDS(ALifeTraderAbstract)
{
	CSE_Abstract* owner = nullptr;
	CSE_Abstract* base() { return owner; }
	xr_string m_character_name, m_character_name_str;
#ifdef XR_USE_RUST
	const shared_str& specific_character();
#else
	int m_community_index = -1, m_reputation = 0, m_rank = 0;
	u32 m_dwMoney = 0;
	shared_str m_icon_name, m_sCharacterProfile, m_SpecificCharacter;
	xr_vector<shared_str> m_CheckedCharacters, m_DefaultCharacters;
	shared_str specific_character();
	void set_specific_character(shared_str);
	shared_str character_profile();
#endif
};
struct RigLevelObject { void* game = nullptr; };
extern RigLevelObject* g_pGameLevel;
inline RigLevelObject& Level() { return *g_pGameLevel; }
enum { eGameIDSingle = 1 };
inline int GameID() { return eGameIDSingle; }
