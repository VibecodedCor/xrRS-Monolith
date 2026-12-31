// Test-rig stand-in for things with bones, for the reactions of bodies and the effects on them.
#pragma once
#include "common.h"
template <class T> struct _quaternion;
struct Fvector4 { float x, y, z, w; void set(float a, float b, float c, float d) { x = a, y = b, z = c, w = d; } };
typedef unsigned char BYTE;
#define PI_MUL_4 12.5663706143591729538505735331180f
#pragma pack(push, 1) // as in vector.h
#include "_matrix.h"
#include "_sphere.h"
#pragma pack(pop)

struct RigDeviceWithCamera : RigDevice { Fvector vCameraPosition{}; };
extern RigDeviceWithCamera DeviceWithCamera;
#define Device DeviceWithCamera

inline u32 hx(float f) { u32 u; memcpy(&u, &f, 4); return f != f ? 0x7fc00000 : u; } // the sign of a NaN is up to the compiler
#define HX3(v) hx((v).x), hx((v).y), hx((v).z)
inline void note_place(LPCSTR what, const Fmatrix& m)
{
	note("%s right %08x %08x %08x up %08x %08x %08x", what, HX3(m.i), HX3(m.j));
	note("front %08x %08x %08x at %08x %08x %08x", HX3(m.k), HX3(m.c));
}

#define PROF_EVENT(...)
#define PROF_CAT(x)
#define START_PROFILE(...) {
#define STOP_PROFILE }
#define ENGINE_API
#undef R_ASSERT3
#define R_ASSERT3(e, m, n) R_ASSERT(e)
#define mk_pair std::make_pair
static const u16 BI_NONE = u16(-1);

// Counts nothing: a rig may leak
template <class T> struct intrusive_ptr
{
	T* p;
	intrusive_ptr(T* _p = nullptr) : p(_p) {}
	template <class U> intrusive_ptr(const intrusive_ptr<U>& o) : p(o.p) {}
	operator T*() const { return p; }
	T* operator->() const { return p; }
};

struct CBoneData { u16 parent; u16 GetParentID() const { return parent; } };
struct CBoneInstance { Fmatrix mTransform; };
class IKinematics;
class IParticleCustom;
struct vis_data { Fsphere sphere; u32 hom_frame; };
struct IRenderVisual
{
	vis_data vis{};
	virtual ~IRenderVisual() {}
	vis_data& getVisData() { return vis; }
	virtual IKinematics* dcast_PKinematics() { return nullptr; }
	virtual IParticleCustom* dcast_ParticleCustom() { return nullptr; }
};
class IKinematics : public virtual IRenderVisual
{
public:
	std::vector<CBoneData> bones;
	std::vector<CBoneInstance> instances;
	std::map<std::string, u16> names;
	CInifile* user_data = nullptr;
	u16 root = 0;
	IKinematics* dcast_PKinematics() override { return this; }
	u16 LL_BoneCount() const { return u16(bones.size()); }
	u16 LL_GetBoneRoot() const { return root; }
	CBoneData& LL_GetData(u16 i) { return bones.at(i); }
	CBoneInstance& LL_GetBoneInstance(u16 i) { return instances.at(i); }
	Fmatrix& LL_GetTransform(u16 i)
	{
		static Fmatrix none;
		if (i < bones.size()) return instances[i].mTransform;
		none.identity();
		return none;
	}
	u16 LL_BoneID(LPCSTR n) const { const auto i = names.find(n); return i == names.end() ? BI_NONE : i->second; }
	CInifile* LL_UserData() const { return user_data; }
};

class DLL_Pure { public: virtual ~DLL_Pure() {} };
class CObject : public DLL_Pure
{
public:
	u16 id = 0;
	Fmatrix xform;
	IRenderVisual* visual = nullptr;
	u16 ID() const { return id; }
	Fmatrix& XFORM() { return xform; }
	const Fvector& Position() const { return xform.c; }
	Fvector& Position() { return xform.c; }
	IRenderVisual* Visual() const { return visual; }
	shared_str cNameSect() const { return "thing"; }
};
