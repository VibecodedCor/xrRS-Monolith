// What the files under test need of the engine.
#pragma once
#include <algorithm>
#include <atomic>
#include <functional>
#include <map>
#include <memory>
#include <set>
#include <string>
#include <vector>
#include <x86intrin.h>
#include "xrCore.h"
#define Device TheDevice // the core stub has a smaller one
#define TREE_WIND_EFFECT
#define ECORE_API
#define ENGINE_API
#define ZeroMemory(p, n) memset((void*)(p), 0, n)
#define CopyMemory memcpy
#define FATAL(x) abort()
#define R_ASSERT(x) do { if (!(x)) abort(); } while (0)
#define XR_RS_CALL(kind)
#define CHK_DX(x) x
typedef unsigned char BYTE;
typedef const char* LPCSTR;
typedef char* LPSTR;
typedef char string256[256];
template <class T, class... P> T* xr_new(P... p) { return new T(p...); }
template <class T> void xr_delete(T*& p) { delete p; p = nullptr; }
template <class A, class B> std::pair<A, B> mk_pair(A a, B b) { return {a, b}; }

// Names, as the engine keeps them
struct str_value { u64 more; char* value; };
struct shared_str
{
	str_value* p = nullptr;
	void* q = nullptr;
	shared_str() {}
	shared_str(const char* t);
	const char* c_str() const { return p ? p->value : nullptr; }
	const char* operator*() const { return c_str(); }
};
inline int xr_strcmp(const shared_str& a, const shared_str& b) { return strcmp(a.c_str(), b.c_str()); }
struct xr_resource { u32 dwReference = 0; };
struct xr_resource_named : xr_resource { shared_str cName; };
template <class T> struct resptr_base {};
template <class T, class C> struct resptr_core
{
	T* p = nullptr;
	T& operator*() const { return *p; }
	T* operator->() const { return p; }
	operator bool() const { return p != nullptr; }
};
struct ID3DBuffer;
struct ID3DShaderReflectionConstantBuffer { u32 size; };
enum D3D_CBUFFER_TYPE {};
struct D3D_SHADER_TYPE_DESC {};
enum { D3DTS_WORLD, D3DTS_VIEW, D3DTS_PROJECTION };
enum { D3D_SRV_DIMENSION_BUFFER = 1, D3D_RETURN_TYPE_UINT = 4, D3D_RETURN_TYPE_FLOAT = 5 };
template <class... P> void xr_sprintf(string256& to, const char* format, P... p) { snprintf(to, 256, format, p...); }
inline void bus_alias(LPSTR out, u32 size, LPCSTR id, bool buffer, bool uint_rows)
{
	snprintf(out, size, !buffer ? "$user$bus_%s" : uint_rows ? "$user$busbufu_%s" : "$user$busbuf_%s", id);
}

// ---- What is told ---------------------------------------------------------------------------------------
#define SETTING(type, name) extern type name;
#include "settings.h"
#undef SETTING
class IRenderable;
namespace fog_volumes { constexpr u32 cells = 70; } // as in FogVolumes.h
#include "bus.h"
#include "scripts.h"
#define VIEWPORT_NEAR Device.ViewportNear
#define DAY_LENGTH 86400.f
#define RDEVICE Device
extern struct DeviceNumbers
{
	u32 dwFrame, dwWidth, dwHeight, Real_Width, Real_Height;
	float fTimeGlobal, fTimeDelta, fFOV, fASPECT, ViewportNear, Current_RenderScale;
	Fvector vCameraPosition, vCameraDirection, vCameraTop;
	Fmatrix mFullTransform, mView, mInvView;
	Fvector2 HaltonJittering[72];
	Fvector4 wind_anim_prev;
	struct { bool now; bool IsSVPFrame() { return now; } } m_SecondViewport;
} Device;
struct CEnvDescriptor
{
	float exec_time, exec_time_loaded;
#include "look.h"
};
struct CEnvDescriptorMixer : CEnvDescriptor { float weight, fog_near, fog_far; };
struct CEnvironment
{
	float wetness_factor;
	Fvector4 wind_anim;
	CEnvDescriptorMixer* CurrentEnv;
	float time;
	float GetGameTime() { return time; }
};
struct IGame_Persistent
{
	CEnvironment environment;
	CEnvironment& Environment() { return environment; }
	ShadersExternalData* m_pGShaderConstants;
	struct { float health, stamina, bleeding; BOOL helmet; } actor_data;
	struct { float pda_display_factor, pda_psy_influence, pda_displaybrightness; } pda_shader_data;
};
extern IGame_Persistent* g_pGamePersistent;
extern struct Renderer { struct { u32 ssfx_taa : 1; u32 smapsize : 16; u32 dx11_hdr10 : 1; u32 ssfx_24 : 1; } o; } RImplementation;
extern struct Fluid { int w, h, d; int GetTextureWidth() { return w; } int GetTextureHeight() { return h; } int GetTextureDepth() { return d; } } FluidManager;
struct CTexture
{
	enum { rstPixel = 0, rstVertex = 257, rstGeometry = rstVertex + 256, rstHull = rstGeometry + 256, rstDomain = rstHull + 256, rstCompute = rstDomain + 256 };
	std::string name;
};
struct ref_texture { std::string name; ref_texture() {} ref_texture(CTexture* t) : name(t->name) { delete t; } };
inline ref_texture make_texture(LPCSTR name) { return new CTexture{name}; }
typedef xr_vector<std::pair<u32, ref_texture>> STextureList;
typedef STextureList TextureStages;

// ---- Both sides -----------------------------------------------------------------------------------------
typedef std::vector<std::string> Log;
extern Log* g_log;
std::string text(const char* format, ...);

struct ConstantSpec
{
	std::string name;
	u32 destination;
	u16 index[6], cls, type;
	u32 size, place; // place: of a picture
	u8 dimension, return_type, components;
	bool used;
};
struct Side
{
	virtual ~Side() {}
	virtual void matrices(const std::vector<Fmatrix>& six) = 0;
	virtual void table(const std::vector<ConstantSpec>& constants, const std::vector<u32>& pictures) = 0; // a new one, sorted
	virtual void fog() = 0;
	virtual void map(int detail) = 0; // -1 for none
	virtual void scale(int detail, float by) = 0;
	virtual void tell() = 0;
	virtual const void* giver(u32 constant) = 0;
	virtual void state(std::vector<u32>& out) = 0;
	virtual void pictures(Log& out) = 0;
	virtual bool fits(u32 place) = 0;
};
Side* new_side_plain();
Side* new_side_engine();
enum { Buffers = 5, BufferSize = 131072 };
