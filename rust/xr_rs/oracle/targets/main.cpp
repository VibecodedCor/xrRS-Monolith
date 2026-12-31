// The constructor of CRenderTarget with the engine around it replaced by a list of all that is asked of it.
#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <cstdlib>
#include <map>
#include <random>
#include <string>
#include <vector>
typedef uint32_t u32; typedef int32_t s32; typedef uint8_t u8; typedef uint16_t u16; typedef const char* LPCSTR; typedef float FLOAT; typedef char string32[32];
#define PROF_EVENT(...)
#define VERIFY(...)
#define R_CHK(x) x
#define _min(a, b) std::min<u32>(a, b)
#define MAKEFOURCC(a, b, c, d) 1
struct Fvector { float x, y, z; float& operator[](int i) { return (&x)[i]; } };
struct Fvector4 { float x, y, z, w; };
enum D3DFORMAT { D3DFMT_A8R8G8B8 = 21, D3DFMT_R5G6B5 = 23, D3DFMT_A2R10G10B10 = 35, D3DFMT_L8 = 50, D3DFMT_D24S8 = 75, D3DFMT_D24X8 = 77, D3DFMT_D32F_LOCKABLE = 82, D3DFMT_R16F = 111,
	D3DFMT_G16R16F = 112, D3DFMT_A16B16G16R16F = 113, D3DFMT_R32F = 114 };
enum { D3DFVF_XYZRHW = 4, D3DFVF_DIFFUSE = 0x40, D3DFVF_SPECULAR = 0x80, D3DFVF_TEX1 = 0x100, D3DFVF_TEX3 = 0x300, D3DFVF_TEX4 = 0x400, D3DFVF_TEX7 = 0x700, D3DFVF_TEX8 = 0x800 };
#define D3DFVF_TEXCOORDSIZE2(i) 0
#define D3DFVF_TEXCOORDSIZE4(i) (2 << (i * 2 + 16))
namespace FVF { enum { F_TL = 0x144, F_TL2uv = 0x244 }; }
struct D3DVERTEXELEMENT9 { u16 stream, offset; u8 type, method, usage, index; };
enum { D3DDECLTYPE_FLOAT4 = 3, D3DDECLMETHOD_DEFAULT = 0, D3DDECLUSAGE_POSITION = 0 };
#define D3DDECL_END() {0xFF, 0, 17, 0, 0, 0}
const u32 BLOOM_size_X = 256, BLOOM_size_Y = 256;

static std::vector<std::string> g_done; // all that was asked for
static const char* g_target; // the object that is being made
static std::string place(const void* member);
struct Later { size_t note; const void* thing; std::string target; }; // the place of a thing that Rust puts there is known at the end
static std::vector<Later> g_later;
template <class... A> void note(const char* f, A... a) { char s[512]; snprintf(s, sizeof s, f, a...); g_done.push_back(s); }
#include "gen/effects.h"

struct Engine_ { struct { s32 mode; s32 GetSkinningMode() { return mode; } void SetSkinningMode(s32 m = 0) { mode = m; } } External; } Engine;
struct IBlender { RenderEffect effect; int sample; };
struct CBlender_Effect : IBlender { explicit CBlender_Effect(RenderEffect e, int s = -1) : IBlender{e, s} {} IBlender* get() { return this; } };
struct ref_geom
{
	void create(u32 form, void* v, void* i) { note("corners %s %x %p %p", place(this).c_str(), form, v, i); }
	void create(D3DVERTEXELEMENT9* e, void* v, void* i) { note("corners %s %d %d %d %d %p %p", place(this).c_str(), e->offset, e->type, e->usage, e[1].stream, v, i); }
	int unused;
};
struct ref_texture { void create(LPCSTR name) { note("texture %s %s", place(this).c_str(), name); } int unused; };
namespace plain
{
struct ref_rt
{
	struct Rt { void* pRT; bool made; } rt;
	Rt* operator->() const { return (Rt*)&rt; }
	void create(LPCSTR name, u32 w, u32 h, D3DFORMAT f, u32 samples = 1, bool uav = false, bool mips = false)
	{
		note("target %s %s %ux%u format %d samples %d %d %d", place(this).c_str(), name, w, h, f, samples, uav, mips), rt.made = true, rt.pRT = &rt;
	}
};
struct ref_shader
{
	void create(LPCSTR name = 0, LPCSTR pictures = 0) { note("shader %s by name %s %s bones %d", place(this).c_str(), name, pictures ? pictures : "-", Engine.External.mode); }
	void create(IBlender* b, LPCSTR name = 0, LPCSTR pictures = 0) { note("shader %s effect %d %d %s %s bones %d", place(this).c_str(), int(b->effect), b->sample, name, pictures ? pictures : "-", Engine.External.mode); }
	int unused;
};
}
struct shared_str { char s[100]; template <class... A> void printf(LPCSTR f, A... a) { sprintf(s, f, a...); } LPCSTR c_str() { return s; } };

#define TEX_jitter_count 5
static std::map<u32, std::string> g_names; // of the members, by their places
template <class T> void name_it(const T& member, std::string name)
{
	if (name == "rt_LUM_pool_0") name = "rt_LUM_old";
	if (name == "rt_LUM_pool_1") name = "rt_LUM_new";
	g_names[u32((const char*)&member - g_target)] = name;
}
// Rows that had one name have one each now.
template <class T, size_t n> void name_it(const T (&row)[n], const std::string& name) { for (size_t i = 0; i < n; ++i) name_it(row[i], name + "_" + std::to_string(i)); }
#define M(name) name_it(t->name, #name);
struct { u32 dwWidth, dwHeight, Target_Width, Target_Height, Real_Width, Real_Height; } Device;
#include "gen/options.h"
struct Options : XrRsRendererOptions { bool ssao_ultra, mrtmixdepth, fp16_blend, albedo_wo, HW_smap, nullrt; }; // the last ones the C++ from before asks for
struct { Options o; } RImplementation;
struct dxRenderDeviceRender
{
	struct All { void Evict() { note("evict"); } } all, *Resources = &all;
	static dxRenderDeviceRender& Instance() { static dxRenderDeviceRender d; return d; }
};
struct { void* Buffer() { return (void*)0x10; } } g_v;
struct { struct { void* Buffer() { return (void*)0x10; } } Vertex; struct { void* Buffer() { return (void*)0x20; } } Index; void* QuadIB = (void*)0x30;
	void set_RT(void* t, u32 i) { note("draws to %u %p", i, t); } void set_ZB(void* z) { note("depth %p", z); } } RCache;
struct Context { void ClearRenderTargetView(void* rt, const float* c) { note("clear %d %s %g %g %g %g", rt && ((plain::ref_rt::Rt*)rt)->made, place(rt).c_str(), c[0], c[1], c[2], c[3]); } } g_context;
struct { struct { u32 id_vendor; } Caps; u32& m_vendor = Caps.id_vendor; Context* pContext = &g_context; void *pBaseRT = (void*)0x40, *pBaseZB = (void*)0x50; } g_old_hw;
u32 ps_r_ssao, ps_r_ssao_mode, ps_r4_atlas_msaa;
int ps_r4_atlas, ps_r4_atlas_width, ps_r4_atlas_height, ps_r4_hdr10_on;
Fvector ps_ssfx_sun_resolution;

namespace plain
{
#include "gen/plain_names.h"
#define HW g_old_hw
struct CRenderTarget
{
#include "gen/members.inc"
	u32 dwWidth, dwHeight;
	void create_light_bodies() { note("light bodies"); }
	void u_setrt(u32 w, u32 h, void* a, void* b, void* c, void* z) { RCache.set_RT(a, 0), RCache.set_RT(b, 1), RCache.set_RT(c, 2), RCache.set_ZB(z); }
	CRenderTarget();
};
#include "gen/plain.inc"
#undef HW
static void names(CRenderTarget* t)
{
#include "gen/names.inc"
}
static void done(CRenderTarget*) {}
}

// ---- As it is now: Rust makes what is drawn into on a graphics card that is not there ----------
#include "../common/card_slots.h"
struct Thing // anything on the graphics card
{
	virtual void unused_0() { abort(); }
	virtual u32 AddRef() { return ++count; }
	virtual u32 Release() { if (--count) return count; --alive; delete this; return 0; }
	UNUSED_4_SLOTS(0_) UNUSED_SLOT(7) UNUSED_SLOT(8) UNUSED_SLOT(9)
	virtual void GetDesc(void* to) { memset(to, 0, 44); } // 10
	u32 count = 1;
	static int alive;
	Thing() { ++alive; }
};
int Thing::alive = 0;
typedef s32 HRESULT;
struct ID3D11Device
{
	UNUSED_4_SLOTS(0_) UNUSED_SLOT(4)
	virtual HRESULT CreateTexture2D(const void* desc, const void*, Thing** to) { *to = new Thing; return 0; } // 5
	UNUSED_SLOT(6) UNUSED_SLOT(7)
	// Refused although it is there, so that Rust tells what it wanted to have
	HRESULT view(Thing** to) { *to = new Thing; return -1; }
	virtual HRESULT CreateUnorderedAccessView(Thing*, const void*, Thing** to) { return view(to); } // 8
	virtual HRESULT CreateRenderTargetView(Thing*, const void*, Thing** to) { return view(to); } // 9
	virtual HRESULT CreateDepthStencilView(Thing*, const void*, Thing** to) { return view(to); } // 10
} g_device;
struct ID3D11DeviceContext : CardSlots
{
	void ClearRenderTargetView(GpuThing* t, const float* c) override
	{
		g_later.push_back({g_done.size(), t});
		note(" %g %g %g %g", c[0], c[1], c[2], c[3]);
	}
} g_card;
typedef Thing ID3DTexture2D, ID3DRenderTargetView, ID3DDepthStencilView, ID3D11UnorderedAccessView, ID3DShaderResourceView;
struct Fmatrix { float m[16]; };
typedef u32 xr_atomic_u32;
struct Shader { std::string is; };
static std::vector<Shader*> g_shaders;
struct { u32 m_vendor; ID3D11DeviceContext* pContext = &g_card; void *pBaseRT = (void*)0x40, *pBaseZB = (void*)0x50; } g_new_hw;
namespace engine
{
#include "gen/target.h"
#define ref_texture CTexture*
#include "gen/crt.h"
#undef ref_texture
struct ref_rt { CRT* p; };
struct ref_shader
{
	Shader* p;
	Shader* _get() { return p; }
	void _clear() { p = nullptr; }
	void made() { g_later.push_back({g_done.size() - 1, p = new Shader}), g_shaders.push_back(p); }
	void create(LPCSTR name = 0, LPCSTR pictures = 0) { note(" by name %s %s bones %d", name, pictures ? pictures : "-", Engine.External.mode); made(); }
	void create(IBlender* b, LPCSTR name = 0, LPCSTR pictures = 0) { note(" effect %d %d %s %s bones %d", int(b->effect), b->sample, name, pictures ? pictures : "-", Engine.External.mode); made(); }
};
XrRsTargetHost target_host()
{
	return {&g_device, true, false, true, [](LPCSTR) { return (CTexture*)nullptr; }, [](CTexture*, ID3DTexture2D*) { return (ID3DShaderResourceView*)nullptr; }, [](CTexture*) {},
		[](ID3DTexture2D*, LPCSTR) {}, [](LPCSTR name, const XrRsTargetWish& w, HRESULT)
		{
			g_later.push_back({g_done.size(), nullptr, name});
			note(" %s %ux%u format %d samples %d %d %d", name, w.width, w.height, w.format, w.samples, w.unordered, w.mips);
		}};
}
#define HW g_new_hw
#include "gen/passes.h"
#include "gen/targets.h"
struct CRenderTarget : KeptTargets
{
#include "gen/new_members.inc"
	void create_light_bodies() { note("light bodies"); }
	CRenderTarget();
};
#include "gen/engine.inc"
#undef HW
static void names(CRenderTarget* t)
{
#define X(name, member, ...) M(member)
	XR_RS_TARGETS(X) XR_RS_MORE_TARGETS(X) XR_RS_PASS_SHADERS(X) XR_RS_MORE_SHADERS(X)
#undef X
#include "gen/new_names.inc"
}
// Says where each thing is now, and gives all back
static void done(CRenderTarget* t)
{
	void** const all = (void**)t;
	const u32 targets = offsetof(KeptTargets, s_nothing) / 8, end = sizeof(CRenderTarget) / 8;
	for (const Later& l : g_later)
	{
		std::string at;
		const char* kind = l.target.empty() ? "clear 1" : "target";
		for (u32 i = 0; i < end; ++i)
		{
			const CRT* c = i < targets ? (CRT*)all[i] : nullptr;
			if (c ? (l.target.empty() ? c->pRT == l.thing : l.target == c->name) : all[i] && all[i] == l.thing) at += " " + place(&all[i]);
			if (!c && all[i] && all[i] == l.thing) kind = "shader";
		}
		g_done[l.note] = kind + (at.empty() ? " NOWHERE" : at) + g_done[l.note];
	}
	const auto host = target_host();
	for (u32 i = 0; i < targets; ++i) if (all[i]) xr_rs_target_drop(host, (CRT*)all[i]);
	if (xr_rs_targets_count(nullptr) || Thing::alive) note("LEFT %u %d", xr_rs_targets_count(nullptr), Thing::alive);
	for (Shader* s : g_shaders) delete s;
	g_shaders.clear();
}
}
static std::string place(const void* member)
{
	const u32 at = u32((const char*)member - g_target);
	const auto n = std::prev(g_names.upper_bound(at));
	return at == n->first ? n->second : n->second + "+" + std::to_string(at - n->first);
}

template <class T> std::vector<std::string> make()
{
	g_done.clear(), g_later.clear(), g_names.clear();
	void* m = calloc(1, sizeof(T));
	g_target = (const char*)m;
	names((T*)m);
	T* t = new (m) T;
	note("is as large as %u %u, shade %u, bones %d", t->dwWidth, t->dwHeight, ps_r_ssao, Engine.External.mode);
	done(t);
	free(m);
	return g_done;
}

int main(int argc, char** argv)
{
	const u32 rounds = atoi(argv[1]), seed = atoi(argv[2]);
	std::mt19937 r(seed);
	size_t things = 0;
	for (u32 round = 0; round < rounds; ++round)
	{
		const auto one = [&](u32 of) { return r() % of; };
		const auto yes = [&] { return one(2); };
		const auto side = [&] { return one(10) ? 200 + one(7000) : 64 + one(200); };
		Device = {side(), side(), side(), side(), side(), side()};
		Options& o = RImplementation.o;
		for (bool* p = &o.ssfx_core; p <= &o.dx11_hdr10; ++p) *p = yes();
		o.mrtmixdepth = o.fp16_blend = o.HW_smap = true; // they always are
		o.albedo_wo = o.nullrt = false;
		o.dx10_msaa &= !o.dx11_hdr10, o.dx10_msaa_samples = 2u << one(3), o.dx10_minmax_sm = one(4), o.ssao_half_data &= o.ssao_opt_data; // see options.rs
		o.HW_smap_FORMAT = yes() ? D3DFMT_D24X8 : D3DFMT_D32F_LOCKABLE;
		const u32 shadows[] = {1536, 2048, 2560, 3072, 4096, 8192};
		o.smapsize = shadows[one(6)];
		const u32 vendors[] = {0x10DE, 0x1002, 0x8086};
		g_new_hw.m_vendor = g_old_hw.Caps.id_vendor = vendors[one(3)];
		ps_r4_atlas = yes(), ps_r4_atlas_width = 256 + one(8000), ps_r4_atlas_height = 256 + one(8000), ps_r4_atlas_msaa = one(4), ps_r4_hdr10_on = o.dx11_hdr10;
		for (float* f = &ps_ssfx_sun_resolution.x; f <= &ps_ssfx_sun_resolution.z; ++f) *f = one(4) ? one(5000) + (yes() ? .75f : 0) : one(2) * .5f;
		ps_r_ssao_mode = one(3), Engine.External.mode = s32(one(6)) - 1;
		const u32 shade = ps_r_ssao = one(6);
		const Options before = o;

		auto a = make<plain::CRenderTarget>();
		o = before, ps_r_ssao = shade;
		auto b = make<engine::CRenderTarget>();
		// This did nothing.
		a.erase(std::remove(a.begin(), a.end(), "evict"), a.end());
		// Nobody draws with these any more, so they are not made.
		a.erase(std::remove_if(a.begin(), a.end(), [](const std::string& s) { return s.find(" ssfx_hud_skin") != std::string::npos; }), a.end());
		// Shaders look for targets by name, so these come first. Among themselves they stay in order.
		const auto order = [](std::vector<std::string>& all, const char* kind) { std::vector<std::string> v; for (auto& s : all) if (!s.compare(0, strlen(kind), kind)) v.push_back(s); return v; };
		bool same = order(a, "target") == order(b, "target") && a.back() == b.back();
		bool shader = false;
		for (auto& s : b) shader |= s[0] == 's', same &= !(shader && s[0] == 't' && s[1] == 'a');
		std::sort(a.begin(), a.end()), std::sort(b.begin(), b.end());
		things += a.size();
		if (same && a == b) continue;
		printf("round %u of seed %u DIFFERS\n", round, seed);
		for (auto& s : a) if (!std::binary_search(b.begin(), b.end(), s)) printf("  only C++:  %s\n", s.c_str());
		for (auto& s : b) if (!std::binary_search(a.begin(), a.end(), s)) printf("  only Rust: %s\n", s.c_str());
		return 1;
	}
	printf("seed %u: %u rounds, %zu comparisons\n", seed, rounds, things);
}
