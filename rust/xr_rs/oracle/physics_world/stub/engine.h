// Test-rig stand-in: what the physics world needs of the engine.
#pragma once
#include "math/xrCore.h"
#include <algorithm>
#include <atomic>
#include <cfloat>
#include <cstdarg>
#include <cstddef>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>
template <class T> struct xr_vector : std::vector<T>
{
	using std::vector<T>::vector;
	void clear_not_free() { this->clear(); }
};
#define XRPHYSICS_API
#define ECORE_API
#define DECLSPEC
#define __stdcall
#define _BCL
#define NODEFAULT __builtin_unreachable()
#define R_ASSERT(e) do { if (!(e)) abort(); } while (0)
#define R_ASSERT2(e, m) R_ASSERT(e)
#ifndef VERIFY
#define VERIFY(...) do {} while (0)
#endif
#ifndef VERIFY2
#define VERIFY2(...) do {} while (0)
#endif
#define PROF_EVENT(...) do {} while (0)
#define PROF_TAG(...) do {} while (0)
#define FALSE 0
#define TRUE 1
#define smart_cast dynamic_cast
typedef int BOOL;
typedef unsigned UINT;
typedef const char* LPCSTR;
#include "_flags.h"
template <class T> void xr_delete(T*& p) { delete p; p = 0; }
template <class T, class... A> T* xr_new(A&&... a) { return new T(a...); }
template <class T> T* xr_alloc(size_t count) { return (T*)calloc(count, sizeof(T)); }
template <class T> struct xr_allocator_t { void construct(T* p) { new (p) T; } };
template <class T> void xr_free(T*& p) { free(p); p = 0; }
inline void Msg(const char*, ...) {}

#include "../3rd party/ode/include/ode/common.h"
#include "../3rd party/ode/include/ode/odemath.h"
#include "../3rd party/ode/include/ode/objects.h"
#include "../3rd party/ode/include/ode/rotation.h"
#include "../3rd party/ode/include/ode/collision.h"
#include "../3rd party/ode/include/ode/collision_space.h"
#include "../3rd party/ode/include/ode/matrix.h"
#include "../3rd party/ode/include/ode/contact.h"
#include "../3rd party/ode/include/ode/mass.h"
#include "../3rd party/ode/ode/src/collision_kernel.h"

namespace xray { class noncopyable {}; }
struct CInifile;
namespace CDB
{
	class TRI
	{
	public:
		u32 verts[3];
		union
		{
			u32 dummy;
			struct { u32 material : 14, suppress : 2, sector : 16; };
		};
	};
	typedef void build_callback(Fvector*, int, TRI*, int, void*);
	struct RESULT
	{
		Fvector verts[3];
		union
		{
			u32 dummy;
			struct { u32 material : 14, suppress : 2, sector : 16; };
		};
		int id;
		float range, u, v;
	};
	enum { OPT_ONLYNEAREST = 1, OPT_CULL = 2 };
}
// The collision model is Rust on both sides, so that the triangles come in the same order.
extern "C"
{
	void* xr_rs_cdb_model_new(const Fvector* v, u32 v_count, const CDB::TRI* t, u32 t_count, Fvector** verts, CDB::TRI** tris);
	void xr_rs_cdb_model_free(void* model);
	u32 xr_rs_cdb_model_build_tree(const void* model);
	void xr_rs_cdb_ray_query(const void* model, const Fvector* start, const Fvector* dir, float range, u32 mode, void (*emit)(void* ctx, const void* hit), void* ctx);
	void xr_rs_cdb_box_query(const void* model, const Fvector* center, const Fvector* dim, u32 mode, void (*emit)(void* ctx, const void* hit), void* ctx);
}
namespace CDB
{
	struct MODEL
	{
		void* rust = 0;
		Fvector* verts = 0;
		TRI* tris = 0;
		void syncronize() {}
		const void* handle() const { return rust; }
	};
}
struct xrXRC
{
	std::vector<CDB::RESULT> found;
	void box_options(u32) {}
	void box_query(const CDB::MODEL* m, const Fvector& center, const Fvector& half)
	{
		found.clear();
		xr_rs_cdb_box_query(m->rust, &center, &half, 0, [](void* ctx, const void* hit) { ((xrXRC*)ctx)->found.push_back(*(const CDB::RESULT*)hit); }, this);
	}
	CDB::RESULT* r_begin() { return found.data(); }
	CDB::RESULT* r_end() { return found.data() + found.size(); }
};
extern xrXRC XRC;
namespace Opcode {}
struct hdrCFORM {};
struct CFileReader { CFileReader(const char*) {} };
// What rays find is not worked out here but random, and noted, so that both sides have to ask for the same
u32 any_below(u32 n);
void note(int what, std::initializer_list<float> numbers); // for the comparison
struct IRenderVisual { virtual struct IKinematics* dcast_PKinematics() { return 0; } };
struct CObject
{
	virtual ~CObject() {}
	virtual IRenderVisual* Visual() { return 0; }
	virtual const Fvector& Position() const { static const Fvector p = {0, 0, 0}; return p; }
	virtual Fmatrix& XFORM() { static Fmatrix m = Fmatrix().identity(); return m; }
	virtual const Fbox& BoundingBox() const { static const Fbox b = {}; return b; }
};
class ICollisionForm;
namespace collide
{
	enum rq_target { rqtStatic = 2, rqtBoth = 3 };
	struct ray_defs
	{
		Fvector start, dir;
		float range;
		u32 flags;
		rq_target tgt;
		ray_defs(const Fvector& s, const Fvector& d, float r, u32 f, rq_target t) : start(s), dir(d), range(r), flags(f), tgt(t) {}
	};
	struct rq_result { CObject* O; float range; int element; };
	struct rq_results
	{
		std::vector<rq_result> all;
		void r_clear() { all.clear(); }
		rq_result* r_begin() { return all.data(); }
		int r_count() { return int(all.size()); }
	};
}
struct CObjectSpace
{
	std::vector<CObject*> hit_by_rays;
	bool RayQuery(collide::rq_results& found, ICollisionForm*, const collide::ray_defs& q)
	{
		note(121, {q.start.x, q.start.y, q.start.z, q.dir.x, q.dir.y, q.dir.z, q.range, float(q.flags)});
		found.r_clear();
		if (any_below(2)) return false;
		return found.all.push_back({0, q.range, int(any_below(5))}), true;
	}
	bool RayPick(const Fvector& start, const Fvector& dir, float range, collide::rq_target, collide::rq_result& r, CObject*)
	{
		note(122, {start.x, start.y, start.z, dir.x, dir.y, dir.z, range});
		if (!any_below(4)) return false;
		r.O = hit_by_rays.empty() || any_below(3) ? 0 : hit_by_rays[any_below(u32(hit_by_rays.size()))];
		r.range = range * float(any_below(1000)) / 1000;
		r.element = r.O ? 0 : int(any_below(100));
		return true;
	}
	Fbox volume;
	CDB::MODEL model;
	CDB::TRI* GetStaticTris() { return model.tris; }
	const Fvector* GetStaticVerts() { return model.verts; }
	CDB::MODEL* GetStaticModel() { return &model; }
	void Load(CFileReader*, void*) {}
	void Create(Fvector*, CDB::TRI*, const hdrCFORM&, void*) {}
	const Fbox& GetBoundingVolume() { return volume; }
};
struct CObjectList
{
	std::vector<CObject*> all; // by their number
	CObject* net_Find(u16 id) { return id < all.size() ? all[id] : 0; }
};

struct shared_name { const char* p; const void* store; }; // 16 bytes, as in the engine
struct SGameMtl
{
	int ID;
	enum { flBounceable = 1ul << 2, flPassable = 1ul << 7, flLiquid = 1ul << 9, flActorObstacle = 1ul << 12, flInjurious = 1ul << 28, flSlowDown = 1ul << 31 };
	shared_name m_Name, m_Desc;
	Flags32 Flags;
	float fPHFriction, fPHDamping, fPHSpring, fPHBounceStartVelocity, fPHBouncing, fFlotationFactor, fShootFactor, fShootFactorMP, fBounceDamageFactor;
};
#define GAMEMTL_NONE_IDX u16(-1)
typedef SGameMtl* GameMtlIt;
struct CGameMtlLibrary
{
	SGameMtl all[8];
	SGameMtl* GetMaterialByIdx(u16 i) { return all + i % 8; }
	u16 GetMaterialIdx(LPCSTR) { return 3; }
	GameMtlIt GetMaterialIt(LPCSTR) { return all + 5; }
	GameMtlIt FirstMaterial() { return all; }
	GameMtlIt LastMaterial() { return all + 8; }
};
extern CGameMtlLibrary* PGMLib;
inline CGameMtlLibrary& GMLibrary() { return *PGMLib; }

struct CStatTimer
{
	int which;
	void Begin() { note(100 + which, {}); }
	void End() { note(110 + which, {}); }
};
struct Statistics { CStatTimer Physics = {0}, ph_collision = {1}, ph_core = {2}; };
struct pureFrame { virtual void OnFrame() = 0; };
struct CRenderDeviceBase
{
	float fTimeDelta, fASPECT = 0.6f;
	Fvector vCameraDirection = {0, 0, 1};
	u32 dwTimeGlobal = 0;
	Statistics statistics;
	Statistics* StatPhysics() { return &statistics; }
	void AddSeqFrame(pureFrame*, bool) {}
	void RemoveSeqFrame(pureFrame*) {}
};

#ifndef REAL_OBJECTS
struct SPHNetState { float v[3]; };
struct CPHSynchronize
{
	dBodyID body;
	void get_State(SPHNetState& s) { memcpy(s.v, dBodyGetPosition(body), 12); }
};
class CPhysicsShell {};
#endif

// The grid of all objects, here a list
enum { STYPE_PHYSIC };
class CPHObject;
struct ISpatial
{
	struct { Fsphere sphere; } spatial;
	struct ISpatialOwner* owner;
	inline CPHObject* dcast_CPHObject();
};
typedef ISpatial* ISpatialShared;
struct ISpatial_DB
{
	std::vector<ISpatial*> all;
	void q_box(xr_vector<ISpatialShared>& found, u32, u32, const Fvector& middle, const Fvector& half)
	{
		found.clear();
		for (ISpatial* s : all)
		{
			const Fsphere& b = s->spatial.sphere;
			if (fabsf(b.P.x - middle.x) < half.x + b.R && fabsf(b.P.y - middle.y) < half.y + b.R && fabsf(b.P.z - middle.z) < half.z + b.R) found.push_back(s);
		}
	}
	void q_ray(xr_vector<ISpatialShared>& found, u32, u32, const Fvector& start, const Fvector& dir, float range)
	{
		note(120, {start.x, start.y, start.z, dir.x, dir.y, dir.z, range});
		found.clear();
		for (ISpatial* s : all)
			if (s->spatial.sphere.P.distance_to(start) < range + s->spatial.sphere.R) found.push_back(s);
	}
};
extern ISpatial_DB *g_SpatialSpace, *g_SpatialSpacePhysic;
struct ISpatialOwner
{
	ISpatial* SpatialComponent = 0;
	void spatial_create(ISpatial_DB*, ISpatialOwner* o, u32) { SpatialComponent = new ISpatial{}; SpatialComponent->owner = o; }
	virtual void spatial_register()
	{
		std::vector<ISpatial*>& all = g_SpatialSpacePhysic->all;
		if (std::find(all.begin(), all.end(), SpatialComponent) == all.end()) all.push_back(SpatialComponent);
	}
	virtual void spatial_unregister()
	{
		std::vector<ISpatial*>& all = g_SpatialSpacePhysic->all;
		all.erase(std::remove(all.begin(), all.end(), SpatialComponent), all.end());
	}
	virtual void spatial_move() {}
	virtual CPHObject* dcast_CPHObject() { return 0; }
	virtual ~ISpatialOwner() { ISpatialOwner::spatial_unregister(); delete SpatialComponent; }
};
inline CPHObject* ISpatial::dcast_CPHObject() { return owner->dcast_CPHObject(); }

#ifdef REAL_OBJECTS
#include "objects_engine.h" // of ../physics_objects
#ifdef REAL_PEOPLE
#include "people_engine.h" // of ../physics_people
#endif
#else
#include "shape_excerpt.h" // made by build.sh
struct IBoneData
{
	Fvector center;
	float mass;
	float get_mass() const { return mass; }
	const Fvector& get_center_of_mass() const { return center; }
};
struct IKinematics
{
	IBoneData bones[8];
	const IBoneData& GetBoneData(u16 id) const { return bones[id & 7]; }
};
struct CPHInterpolation
{
	void UpdatePositions() {}
	void UpdateRotations() {}
};
#endif
#define DEFINE_VECTOR(T, N, I) typedef xr_vector<T> N; typedef xr_vector<T>::iterator I;
#define CopyMemory memcpy

inline void LoadParams() {}
