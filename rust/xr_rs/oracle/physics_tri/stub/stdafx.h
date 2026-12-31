// Test-rig stand-in for xrPhysics' stdafx.h and what the triangle collider uses of the engine. The
// maths (xrCore/vector.h), the ODE headers and the collider itself are the engine's own files.
#pragma once
#include "math/xrCore.h"
#include <cstdarg>
#include <malloc.h>
#include <string>
#include <vector>

#define __stdcall
#define _cdecl
#define _BCL
#define XRPHYSICS_API
#define XRPHYSICS_EXPORTS
#define XRCDB_API
#define dSINGLE
#define VERIFY2(...) do {} while (0)
#define R_ASSERT(e) do { if (!(e)) abort(); } while (0)
#define NODEFAULT __builtin_unreachable()
#undef M_SQRT1_2 // vector.h has it as a float, and ODE makes a macro of it if there is none
typedef int BOOL;
typedef unsigned int UINT;
#include "_flags.h"

template <class T> struct xr_vector : std::vector<T>
{
	void clear_not_free() { this->erase(this->begin(), this->end()); }
	void clear() { clear_not_free(); }
};
template <class T, class... A> T* xr_new(A&&... a) { return new T(std::forward<A>(a)...); }
template <class T> void xr_delete(T*& p) { delete p; p = nullptr; }

inline std::vector<std::string> g_messages; // the engine's log
inline void Msg(const char* format, ...)
{
	char text[1024];
	va_list args;
	va_start(args, format);
	vsnprintf(text, sizeof text, format, args);
	va_end(args);
	g_messages.push_back(text);
}

class CInifile;
namespace Opcode {}
class CPHObject;
namespace CDB
{
	class MODEL {};
	struct RESULT { int id; };
#include "tri_excerpt.h" // class TRI
}

// The level. The look-up tries every triangle instead of the engine's box tree.
struct CObjectSpace
{
	std::vector<CDB::TRI> tris;
	std::vector<Fvector> verts;
	CDB::MODEL model;
	CDB::TRI* GetStaticTris() { return tris.data(); }
	const Fvector* GetStaticVerts() { return verts.data(); }
	CDB::MODEL* GetStaticModel() { return &model; }
};
struct CPHWorld
{
	CObjectSpace space;
	CObjectSpace& ObjectSpace() { return space; }
};
extern CPHWorld* ph_world;
inline CPHWorld& inl_ph_world() { return *ph_world; }

struct xrXRC
{
	std::vector<CDB::RESULT> results;
	u64 queries = 0;
	void box_options(u32) {}
	void box_query(const CDB::MODEL*, const Fvector& center, const Fvector& half);
	CDB::RESULT* r_begin() { return results.data(); }
	CDB::RESULT* r_end() { return results.data() + results.size(); }
};
extern xrXRC XRC;

struct SGameMtl
{
	enum { flPassable = 1 << 7 };
	Flags32 Flags;
};
struct Materials
{
	SGameMtl list[8];
	SGameMtl* GetMaterialByIdx(u16 i) { return &list[i & 7]; }
};
extern Materials g_materials;
inline Materials& GMLibrary() { return g_materials; }
