// Test-rig stand-in for what all rules of the game include: the engine's base types, a log, a config
// made up by the rig, and shared strings that are equal if their pointers are, as in the engine.
// Several people add pieces at the same time, so what only one piece needs goes to its own stub.
#pragma once
#include <algorithm>
#include <atomic>
#include <cfloat>
#include <cmath>
#include <cstdarg>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <functional>
#include <map>
#include <math.h>
#include <mutex>
#include <set>
#include <string>
#include <vector>
#include <x86intrin.h>

#define XRGAME_EXPORTS
#define _M_AMD64
#define MASTER_GOLD
#define __int64 long long
#define _MAX_PATH 260
#define IC inline
#define ICF inline
#define ICN __attribute__((noinline))
#define XRCORE_API
#define __stdcall
#define TRUE 1
#define FALSE 0
#define VERIFY(...) do {} while (0)
#define VERIFY2(...) do {} while (0)
#define VERIFY3(...) do {} while (0)
#define THROW2(...) do {} while (0)
#define THROW3(...) do {} while (0)
#define NODEFAULT __builtin_unreachable()
[[noreturn]] void rig_fail(const char* what);
#define R_ASSERT(e) do { if (!(e)) rig_fail(#e); } while (0)
#define R_ASSERT2(e, m) R_ASSERT(e)
#define smart_cast dynamic_cast
inline double _copysign(double a, double b) { return copysign(a, b); }
inline int _finite(double x) { return std::isfinite(x); }

typedef unsigned int DWORD;
typedef const char* LPCSTR;
typedef char* LPSTR;
#include "_types.h"
#define _FPCLASS_SNAN 1
#define _FPCLASS_QNAN 2
#define _FPCLASS_NINF 4
#define _FPCLASS_ND 16
#define _FPCLASS_PD 128
#define _FPCLASS_PINF 512
inline int _fpclass(double x) { return x != x ? _FPCLASS_QNAN : std::isinf(x) ? (x < 0 ? _FPCLASS_NINF : _FPCLASS_PINF) : 0; }
template <class T> struct xr_vector : std::vector<T>
{
	using std::vector<T>::vector;
	void clear_not_free() { this->clear(); }
	void erase_fast(typename std::vector<T>::iterator i) { *i = this->back(); this->pop_back(); }
};
template <class K, class P = std::less<K>> using xr_set = std::set<K, P>;
template <class K, class V, class P = std::less<K>> using xr_map = std::map<K, V, P>;
#define DEFINE_VECTOR(t, name, it) typedef xr_vector<t> name; typedef name::iterator it
#define DEFINE_MAP(k, t, name, it) typedef xr_map<k, t> name; typedef name::iterator it
#define EPS 0.0000100f
#define EPS_S 0.0000001f
#define EPS_L 0.0010000f
#define PI 3.1415926535897932384626433832795f
#define PI_DIV_2 1.5707963267948966192313216916398f
#define PI_MUL_2 6.2831853071795864769252867665590f
#include "_math_excerpt.h"
#pragma pack(push, 1) // as in vector.h
#include "_random.h"
#pragma pack(pop)
extern CRandom Random; // the engine's
struct RigDevice
{
	u32 dwTimeGlobal = 0, dwTimeDelta = 30, dwFrame = 0, dwPrecacheFrame = 0;
	float fTimeGlobal = 0.f, fTimeDelta = 0.03f;
	template <class T> void hud_to_world(T&) {}
	template <class T> void cam_to_world(T&) {}
	template <class T> void world_to_hud(T&) {}
	template <class T> void hud_to_world_dir(T&) {}
	template <class T> void world_to_hud_dir(T&) {}
};
extern RigDevice Device;
#pragma pack(push, 1) // as in vector.h
#include "_vector3d.h"
#include "_vector2.h"
#pragma pack(pop)
#include "_flags.h"
#ifdef RIG_COLORS
typedef unsigned char BYTE;
#pragma pack(push, 1) // as in vector.h
#include "_color.h"
#pragma pack(pop)
#endif
#undef min
#undef max

template <class T, class... A> T* xr_new(A&&... a) { return new T(std::forward<A>(a)...); }
template <class T> void xr_delete(T*& p) { delete p; p = nullptr; }
#define type_max(T) (std::numeric_limits<T>::max())

#define xr_sprintf(d, ...) snprintf(d, sizeof(d), __VA_ARGS__)
template <class... S> void strconcat(int size, char* d, S... s) { *d = 0; (strncat(d, s, size - 1 - strlen(d)), ...); }
inline void xr_strcpy(char* d, u32, LPCSTR s) { strcpy(d, s); }
template <int N> void xr_strcpy(char (&d)[N], LPCSTR s) { strcpy(d, s); }
#ifdef RIG_WHOLE_TEXTS
struct str_value { u32 used; LPCSTR value; size_t hash; u32 length; }; // for Rust that reads them
#else
struct str_value { LPCSTR value; size_t hash; }; // the engine's counts its users too
#endif
class shared_str
{
	struct Text : str_value { std::string text; };
	const Text* p = nullptr;
	const void* store = nullptr; // the engine's has a second pointer too
public:
	shared_str() {}
	shared_str(LPCSTR s)
	{
		// One behind the other, so that lists sorted by address are the same in every run
		static Text* const all = new Text[1 << 16];
		static std::map<std::string, int> places;
		if (!s)
			return;
		const auto place = places.insert({s, int(places.size())});
		p = &all[place.first->second];
		if (place.second)
		{
			all[place.first->second].text = s;
			all[place.first->second].value = all[place.first->second].text.c_str();
#ifdef RIG_WHOLE_TEXTS
			all[place.first->second].length = u32(all[place.first->second].text.size());
#endif
		}
	}
	const str_value* _get() const { return p; }
	void _set(LPCSTR s) { *this = shared_str(s); }
	LPCSTR c_str() const { return p ? p->value : nullptr; }
	LPCSTR operator*() const { return c_str(); }
	bool operator!() const { return !p; }
	bool equal(const shared_str& s) const { return p == s.p; }
	u32 size() const { return p ? u32(p->text.size()) : 0; }
	bool operator==(const shared_str& s) const { return p == s.p; }
	bool operator<(const shared_str& s) const { return p < s.p; }
};
// Parts of lines, for the pieces that have xr_trims.cpp
#define xr_strlen strlen
LPSTR _TrimLeft(LPSTR);
LPSTR _TrimRight(LPSTR);
LPSTR _Trim(LPSTR);
LPCSTR _SetPos(LPCSTR, u32, char separator = ',');
LPCSTR _CopyVal(LPCSTR, LPSTR, u32 const, char separator = ',');
int _GetItemCount(LPCSTR, char separator = ',');
LPSTR _GetItem(LPCSTR, int, LPSTR, u32 const, char separator = ',', LPCSTR = "", bool trim = true);
template <int count> LPSTR _GetItem(LPCSTR src, int index, char (&dst)[count], char separator = ',') { return _GetItem(src, index, dst, count, separator); }
inline int xr_strcmp(LPCSTR a, LPCSTR b) { return strcmp(a, b); }
inline int xr_strcmp(const shared_str& a, const shared_str& b) { return a == b ? 0 : strcmp(*a, *b); }
inline int xr_strcmp(const shared_str& a, LPCSTR b) { return strcmp(*a, b); }

void Msg(LPCSTR, ...); // the engine's log
void note(LPCSTR, ...); // what the rig compares
u32 pick(u32 n); // the rig's own random numbers, the same in all modes as long as the calls are
float real(float from, float to);
inline bool chance(u32 percent) { return pick(100) < percent; }

struct RigConfig
{
	std::map<std::string, std::string> lines; // the names of the lines are different in all sections
	bool line_exist(LPCSTR, LPCSTR l) const { return lines.count(l) != 0; }
	LPCSTR r_string(LPCSTR, LPCSTR l) const { auto i = lines.find(l); if (i == lines.end()) rig_fail(l); return i->second.c_str(); }
	LPCSTR r_string(const shared_str& s, LPCSTR l) const { return r_string(*s, l); }
	float r_float(LPCSTR s, LPCSTR l) const { return (float)atof(r_string(s, l)); }
	int r_s32(LPCSTR s, LPCSTR l) const { return atoi(r_string(s, l)); }
	float r_float(const shared_str& s, LPCSTR l) const { return r_float(*s, l); }
	s16 r_s16(LPCSTR s, LPCSTR l) const { return (s16)atoi(r_string(s, l)); }
	u32 r_u32(LPCSTR s, LPCSTR l) const { return (u32)atoi(r_string(s, l)); }
	bool line_exist(const shared_str& s, LPCSTR l) const { return line_exist(*s, l); }
	bool r_bool(const shared_str& s, LPCSTR l) const { return r_bool(*s, l); }
	bool r_bool(LPCSTR s, LPCSTR l) const { return !strcmp(r_string(s, l), "true"); }
	Ivector2 r_ivector2(LPCSTR s, LPCSTR l) const { Ivector2 v; sscanf(r_string(s, l), "%d,%d", &v.x, &v.y); return v; }
	Fvector r_fvector3(LPCSTR s, LPCSTR l) const { Fvector v; sscanf(r_string(s, l), "%f,%f,%f", &v.x, &v.y, &v.z); return v; }
	Fvector r_fvector3(const shared_str& s, LPCSTR l) const { return r_fvector3(*s, l); }
	Fvector2 r_fvector2(LPCSTR s, LPCSTR l) const { Fvector2 v; sscanf(r_string(s, l), "%f,%f", &v.x, &v.y); return v; }
#ifdef RIG_COLORS
	Fcolor r_fcolor(LPCSTR s, LPCSTR l) const { Fcolor c; sscanf(r_string(s, l), "%f,%f,%f,%f", &c.r, &c.g, &c.b, &c.a); return c; }
	Fcolor r_fcolor(const shared_str& s, LPCSTR l) const { return r_fcolor(*s, l); }
#endif
#ifdef RIG_CONFIG_EXTRA // what only one piece reads: its stub defines this before it includes common.h
	RIG_CONFIG_EXTRA
#endif
	u8 r_u8(LPCSTR s, LPCSTR l) const { return (u8)atoi(r_string(s, l)); }
	u8 r_u8(const shared_str& s, LPCSTR l) const { return r_u8(*s, l); }
	bool section_exist(const shared_str& s) const { return sections.count(*s) != 0; }
	std::set<std::string> sections;
	void set(LPCSTR l, const Fvector& v) { char s[96]; snprintf(s, sizeof(s), "%.6g,%.6g,%.6g", v.x, v.y, v.z); lines[l] = s; }
	void set(LPCSTR l, int v) { lines[l] = std::to_string(v); }
	void set(LPCSTR l, float v) { char s[64]; snprintf(s, sizeof(s), "%.6g", v); lines[l] = s; }
};
extern RigConfig* pSettings;
#define READ_IF_EXISTS(ltx, method, section, name, value) ((ltx->line_exist(section, name)) ? (ltx->method(section, name)) : (value))
// A config file: sections with lines, in the order they were written
struct CInifile
{
	struct Item { shared_str first, second; };
	typedef xr_vector<Item>::const_iterator SectCIt;
	struct Sect { xr_vector<Item> Data; };
	std::map<std::string, Sect> all;
	bool section_exist(const shared_str& s) const { return all.count(*s) != 0; }
	Sect& r_section(const shared_str& s) { return all[*s]; }
};
// The engine's is a sorted list too
template <class K, class V, class P = std::less<K>>
struct associative_vector : xr_vector<std::pair<K, V>>
{
	typedef xr_vector<std::pair<K, V>> list;
	typedef typename list::iterator iterator;
	typedef typename list::const_iterator const_iterator;
	iterator find(const K& k) { return std::find_if(list::begin(), list::end(), [&](auto& p) { return p.first == k; }); }
	const_iterator find(const K& k) const { return std::find_if(list::begin(), list::end(), [&](auto& p) { return p.first == k; }); }
	void insert(const std::pair<K, V>& p)
	{
		if (auto i = find(p.first); i != list::end())
		{
			i->second = p.second;
			return;
		}
		list::push_back(p);
		std::sort(list::begin(), list::end(), [](auto& a, auto& b) { return a.first < b.first; });
	}
};
struct RigCore
{
	LPCSTR Params = "";
	struct { template <class T> bool test(T) const { return false; } } ParamsData;
};
extern RigCore Core;
typedef union { struct { u32 LowPart; int HighPart; }; long long QuadPart; } LARGE_INTEGER;
inline int QueryPerformanceCounter(LARGE_INTEGER* v) { v->QuadPart = __rdtsc() / 1000; return 1; }
inline int QueryPerformanceFrequency(LARGE_INTEGER* v) { v->QuadPart = 3000000; return 1; }
inline DWORD GetCurrentThreadId() { return 1; }

namespace collide
{
	struct ray_defs
	{
		Fvector start, dir;
		float range;
		u32 flags;
		int tgt;
		ray_defs() {}
		ray_defs(const Fvector& s, const Fvector& d, float r, u32 f, int t) : start(s), dir(d), range(r), flags(f), tgt(t) {}
	};
}
// How high the middle of somebody is, as these rigs make it up
inline float rig_height(u16 id) { return .5f + .1f * float(id % 7); }
class CObject;
