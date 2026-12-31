// What the files under test need of the engine, and a stand-in for Direct3D. Both sides use this one, g_side says whose turn it is.
//
// What is made, and what is cleared while things are made, may come in any order. A drawing is written down with all that it
// depends on: what it draws into, the shader, the textures, the corners.
#pragma once
#include <immintrin.h>
#include <algorithm>
#include <cstdarg>
#include <functional>
#include <map>
#include <memory>
#include <set>
#include <string>
#include <vector>
#include <x86intrin.h>
#include "xrCore.h"
#define USE_DX10
#define USE_DX11
typedef const char* LPCSTR;
typedef u32 UINT;
typedef int HRESULT;
typedef u8 BYTE;
typedef float FLOAT;
typedef std::string xr_string;
typedef char string32[32];
#define ZeroMemory(p, n) memset((void*)(p), 0, (n))
#define PIX_EVENT(x)
#undef CHK_DX
#define CHK_DX(x) do { if ((x) < 0) abort(); } while (0)
#undef _RELEASE
#define _RELEASE(x) do { if (x) (x)->Release(); (x) = nullptr; } while (0)
#define clear_not_free clear
#define xr_sprintf sprintf
#undef xr_new
#undef xr_delete
#undef xr_free
template <class T> T* xr_new() { return new T(); }
template <class T, class A, class B, class C, class D> T* xr_new(A a, B b, C c, D d) { return new T(a, b, c, d); }
template <class T> void xr_delete(T*& p) { delete p; p = nullptr; }
template <class T> T* xr_alloc(u32 n) { return (T*)malloc(n * sizeof(T)); }
template <class T> void xr_free(T*& p) { free(p); p = nullptr; }
struct xr_token { const char* name; int id; };

struct Named;
struct SideState // of the side that runs now
{
	std::vector<u32> log;
	std::vector<std::vector<u32>> made; // while things are made
	bool making = true;
	u32 cells = 0; // how many 3D textures there were
	int alive = 0;
	u32 random = 1;
	std::map<std::string, Named*> names;
	// What the next drawing goes into, and how
	std::string target[4], depth;
	float viewport[6] = {};
	u32 size[2] = {};
	Fmatrix world;
	u32 shader = 0;
	std::map<u32, std::string> bound; // in place of what the shader has there
	std::map<std::string, std::string> shown; // textures by name

	void words(const void* p, size_t bytes) { const u32* w = (const u32*)p; log.insert(log.end(), w, w + bytes / 4); }
	void text(const std::string& s) { log.push_back(u32(s.size())); for (char c : s) log.push_back(u8(c)); }
	void settle()
	{
		std::sort(made.begin(), made.end());
		for (auto& m : made) log.insert(log.end(), m.begin(), m.end());
		made.clear();
	}
};
extern SideState* g_side;
template <class... A> void note(u32 what, A... a) { for (u32 x : {what, u32(a)...}) g_side->log.push_back(x); }
// One thing that is made
template <class F> void make(u32 what, const F& f)
{
	std::vector<u32> before;
	before.swap(g_side->log);
	note(what);
	f();
	before.swap(g_side->log);
	if (g_side->making) g_side->made.push_back(before);
	else g_side->log.insert(g_side->log.end(), before.begin(), before.end());
}
#undef Msg
#define Msg engine_log
inline void engine_log(const char* format, ...)
{
	char text[2048];
	va_list all;
	va_start(all, format);
	vsnprintf(text, sizeof text, format, all);
	va_end(all);
	make(9001, [&] { g_side->text(text); });
}
#undef rand
#define rand side_rand
#undef RAND_MAX
#define RAND_MAX 0x7fff
inline int side_rand() { g_side->random = g_side->random * 214013 + 2531011; return g_side->random >> 16 & 0x7fff; }

struct shared_str
{
	std::string s;
	shared_str() {}
	shared_str(const char* t) : s(t ? t : "") {}
};

// Direct3D 11, with the functions at the places in the table that they have there: Rust calls them by number.

struct IUnknown_
{
	u32 refs = 1;
	std::string name; // what both sides have in common
	IUnknown_() { ++g_side->alive; }
	virtual int QueryInterface(const void*, void**) { abort(); }
	virtual u32 AddRef() { if (!refs) abort(); return ++refs; }
	virtual u32 Release() // the memory stays, to see who uses it later
	{
		if (!refs) abort();
		if (--refs == 0) --g_side->alive, name = "gone";
		return refs;
	}
};
inline std::string name_of(const IUnknown_* o) { return o ? o->name : "nothing"; }
#define UNUSED(n) virtual void unused_##n() { abort(); }
#define UNUSED_4(n) UNUSED(n##0) UNUSED(n##1) UNUSED(n##2) UNUSED(n##3)
#define UNUSED_10(n) UNUSED(n##0) UNUSED(n##1) UNUSED(n##2) UNUSED(n##3) UNUSED(n##4) UNUSED(n##5) UNUSED(n##6) UNUSED(n##7) UNUSED(n##8) UNUSED(n##9)
struct ID3D11Resource : IUnknown_ { u32 depth = 0; };
struct ID3D11Buffer : ID3D11Resource { std::vector<u8> data; };
struct ID3D11View : IUnknown_ {};
struct ID3D11RenderTargetView : ID3D11View {};
struct ID3D11DepthStencilView : ID3D11View {};
struct ID3D11ShaderResourceView : ID3D11View {};
typedef ID3D11Resource ID3DBaseTexture;
struct ID3DTexture1D : ID3D11Resource {};
struct ID3DTexture2D : ID3D11Resource {};
struct ID3DTexture3D : ID3D11Resource {};
typedef ID3D11Buffer ID3DBuffer, ID3DVertexBuffer, ID3DIndexBuffer;
typedef ID3D11RenderTargetView ID3DRenderTargetView;
typedef ID3D11ShaderResourceView ID3DShaderResourceView;
enum DXGI_FORMAT { DXGI_FORMAT_R16G16B16A16_FLOAT = 10, DXGI_FORMAT_R16_FLOAT = 54, DXGI_FORMAT_R8_UNORM = 61 };
enum D3DFORMAT { D3DFMT_R32F = 114, D3DFMT_A32B32G32R32F = 116 };
enum { D3DPT_TRIANGLELIST = 4, D3DPT_TRIANGLESTRIP = 5, D3D_USAGE_DEFAULT = 0, D3D_BIND_SHADER_RESOURCE = 8, D3D10_BIND_SHADER_RESOURCE = 8, D3D10_BIND_RENDER_TARGET = 32, D3D_SRV_DIMENSION_TEXTURE3D = 8, D3D_RTV_DIMENSION_TEXTURE3D = 8 };
struct D3D_TEXTURE1D_DESC { UINT Width, MipLevels, ArraySize; DXGI_FORMAT Format; UINT Usage, BindFlags, CPUAccessFlags, MiscFlags; };
struct D3D_TEXTURE3D_DESC { UINT Width, Height, Depth, MipLevels; DXGI_FORMAT Format; UINT Usage, BindFlags, CPUAccessFlags, MiscFlags; };
struct D3D_SUBRESOURCE_DATA { const void* pSysMem; UINT SysMemPitch, SysMemSlicePitch; };
struct D3D_SHADER_RESOURCE_VIEW_DESC { DXGI_FORMAT Format; UINT ViewDimension; struct { UINT MostDetailedMip, MipLevels; } Texture3D; };
struct D3D_RENDER_TARGET_VIEW_DESC { DXGI_FORMAT Format; UINT ViewDimension; struct { UINT MipSlice, FirstWSlice, WSize; } Texture3D; };
struct D3D_VIEWPORT { float TopLeftX, TopLeftY, Width, Height, MinDepth, MaxDepth; };
extern int g_makes_until_full; // then there is no memory
inline bool full() { return g_makes_until_full >= 0 && g_makes_until_full-- == 0; }

struct ID3D11Device : IUnknown_
{
	UNUSED(3)
	virtual int CreateTexture1D(const D3D_TEXTURE1D_DESC* d, const D3D_SUBRESOURCE_DATA* s, ID3DTexture1D** to)
	{
		if (full()) return -1;
		make(1001, [&] { g_side->words(d, sizeof *d), g_side->words(s->pSysMem, s->SysMemPitch); });
		*to = new ID3DTexture1D, (*to)->name = "line";
		return 0;
	}
	virtual int CreateTexture2D(const u32* d, const D3D_SUBRESOURCE_DATA* s, ID3DTexture2D** to)
	{
		if (full()) return -1;
		make(1002, [&] { g_side->words(d, 44), g_side->words(s->pSysMem, s->SysMemPitch * d[1]); });
		*to = new ID3DTexture2D, (*to)->name = "picture";
		return 0;
	}
	virtual int CreateTexture3D(const D3D_TEXTURE3D_DESC* d, const D3D_SUBRESOURCE_DATA* s, ID3DTexture3D** to)
	{
		if (full()) return -1;
		*to = new ID3DTexture3D, (*to)->name = "cells " + std::to_string(g_side->cells++), (*to)->depth = d->Depth;
		make(1003, [&] { g_side->text((*to)->name), g_side->words(d, sizeof *d), note(s != nullptr); });
		return 0;
	}
	virtual int CreateShaderResourceView(ID3D11Resource* r, const void*, ID3D11ShaderResourceView** to) // CTexture makes them on the other side
	{
		if (full()) return -1;
		*to = new ID3D11ShaderResourceView, (*to)->name = r->name;
		return 0;
	}
	UNUSED(8)
	virtual int CreateRenderTargetView(ID3D11Resource* r, const D3D_RENDER_TARGET_VIEW_DESC* d, ID3D11RenderTargetView** to)
	{
		if (full()) return -1;
		*to = new ID3D11RenderTargetView, (*to)->name = r->name;
		make(1004, [&] { g_side->text(r->name), g_side->words(d, sizeof *d); });
		return 0;
	}
};
struct ID3D11DeviceContext : IUnknown_
{
	UNUSED(3) UNUSED(4) UNUSED(5) UNUSED(6) UNUSED(7) UNUSED(8) UNUSED(9) UNUSED_10(1) UNUSED_10(2) UNUSED_10(3) UNUSED_4(4)
	virtual void RSSetViewports(UINT n, const D3D_VIEWPORT* v) { if (n != 1) abort(); memcpy(g_side->viewport, v, sizeof *v); } // 44
	UNUSED(45) UNUSED(46) UNUSED(47) UNUSED(48) UNUSED(49)
	virtual void ClearRenderTargetView(ID3D11RenderTargetView* v, const float* color) // 50
	{
		make(50, [&] { g_side->text(name_of(v)), g_side->words(color, 16); });
	}
};
extern ID3D11Device* g_d3d;
struct HWStub
{
	ID3D11Device* pDevice;
	ID3D11DeviceContext* pContext;
	ID3D11DepthStencilView* pBaseZB;
	struct { void increment_stats(u32, int, int) {} } stats_manager;
};
extern HWStub HW;
enum { enum_stats_buffer_type_index, D3DPOOL_MANAGED };
extern "C" int xr_rs_card_picture(ID3D11Device* device, u32 kind, u32 w, u32 h, const void* data, ID3DTexture2D** to, void* view);
namespace dx10TextureUtils
{
	enum PictureKind { SmokeNoise = 5 };
	inline int CreatePicture(PictureKind kind, u32 w, u32 h, const void* data, ID3DTexture2D** to) { return xr_rs_card_picture(HW.pDevice, kind, w, h, data, to, nullptr); }
}
namespace dx10BufferUtils
{
	inline int CreateVertexBuffer(ID3D11Buffer** to, const void* data, UINT bytes)
	{
		*to = new ID3D11Buffer;
		(*to)->data.assign((const u8*)data, (const u8*)data + bytes);
		return 0;
	}
	inline int CreateIndexBuffer(ID3D11Buffer** to, const void* data, UINT bytes) { return CreateVertexBuffer(to, data, bytes); }
}

// The maths of D3DX, as its documentation has it

struct D3DXVECTOR3 { float x, y, z; D3DXVECTOR3() {} D3DXVECTOR3(float a, float b, float c) : x(a), y(b), z(c) {} };
struct D3DXVECTOR4 { float x, y, z, w; };
struct D3DXMATRIX { union { float m[4][4]; struct { float _11, _12, _13, _14, _21, _22, _23, _24, _31, _32, _33, _34, _41, _42, _43, _44; }; }; };
inline D3DXMATRIX* D3DXMatrixMultiply(D3DXMATRIX* out, const D3DXMATRIX* a, const D3DXMATRIX* b)
{
	D3DXMATRIX r;
	for (int i = 0; i < 4; ++i)
		for (int k = 0; k < 4; ++k) r.m[i][k] = a->m[i][0] * b->m[0][k] + a->m[i][1] * b->m[1][k] + a->m[i][2] * b->m[2][k] + a->m[i][3] * b->m[3][k];
	*out = r;
	return out;
}
inline D3DXMATRIX operator*(const D3DXMATRIX& a, const D3DXMATRIX& b) { D3DXMATRIX r; return *D3DXMatrixMultiply(&r, &a, &b); }
inline void D3DXMatrixScaling(D3DXMATRIX* m, float x, float y, float z) { memset(m, 0, sizeof *m), m->_11 = x, m->_22 = y, m->_33 = z, m->_44 = 1; }
inline void D3DXMatrixIdentity(D3DXMATRIX* m) { D3DXMatrixScaling(m, 1, 1, 1); }
inline void D3DXMatrixTranslation(D3DXMATRIX* m, float x, float y, float z) { D3DXMatrixIdentity(m), m->_41 = x, m->_42 = y, m->_43 = z; }
extern "C" void xr_rs_matrix_inverse(Fmatrix& out, const Fmatrix& m); // both sides use this one
inline D3DXMATRIX* D3DXMatrixInverse(D3DXMATRIX* out, float*, const D3DXMATRIX* m) { return xr_rs_matrix_inverse(*(Fmatrix*)out, *(const Fmatrix*)m), out; }
inline float D3DXVec3Length(const D3DXVECTOR3* v) { return sqrtf(v->x * v->x + v->y * v->y + v->z * v->z); }
inline void D3DXVec3Transform(D3DXVECTOR4* out, const D3DXVECTOR3* v, const D3DXMATRIX* m)
{
	for (int k = 0; k < 4; ++k) (&out->x)[k] = v->x * m->m[0][k] + v->y * m->m[1][k] + v->z * m->m[2][k] + m->m[3][k];
}
struct D3DXFLOAT16 { u16 v; };
__attribute__((target("f16c"))) inline void D3DXFloat32To16Array(D3DXFLOAT16* out, const float* in, u32 n) { for (u32 i = 0; i < n; ++i) out[i].v = u16(_cvtss_sh(in[i], 0)); }

// Things by name

struct Named
{
	std::string name;
	u32 holders = 0;
	virtual ~Named() { g_side->names.erase(name); }
};
template <class T> struct ref
{
	T* p = nullptr;
	ref() {}
	ref(T* t) { set(t); }
	ref(const ref& r) { set(r.p); }
	~ref() { set(nullptr); }
	ref& operator=(const ref& r) { set(r.p); return *this; }
	ref& operator=(T* t) { set(t); return *this; }
	ref& operator=(int) { set(nullptr); return *this; }
	ref& operator=(std::nullptr_t) { set(nullptr); return *this; }
	void set(T* t) { if (t) ++t->holders; if (p && !--p->holders) delete p; p = t; }
	T* operator->() const { if (!p) abort(); return p; }
	T& operator*() const { if (!p) abort(); return *p; }
	T* _get() const { return p; }
	operator bool() const { return p; }
	void create(LPCSTR name) { set(T::named(name)); }
	template <class... A> void create(LPCSTR name, A... a) { set(T::named(name, a...)); }
};
struct CTexture : Named
{
	ID3DBaseTexture* surface = nullptr;
	ID3DShaderResourceView* view = nullptr;
	static CTexture* named(LPCSTR name)
	{
		Named*& t = g_side->names[name];
		if (!t) t = new CTexture, t->name = name;
		return (CTexture*)t;
	}
	~CTexture() { surface_set(nullptr); }
	void surface_set(ID3DBaseTexture* s)
	{
		if (s) s->AddRef();
		_RELEASE(surface);
		_RELEASE(view);
		surface = s;
		if (s) g_side->shown[name] = s->name; else g_side->shown.erase(name);
	}
	void view_set(ID3DBaseTexture* s, ID3DShaderResourceView* v)
	{
		if (s->name != v->name) abort();
		surface_set(s);
		v->AddRef();
		view = v;
	}
	ID3DBaseTexture* surface_get() { if (surface) surface->AddRef(); return surface; }
	void bind(u32 place) { g_side->bound[place] = name_of(surface); }
};
typedef ref<CTexture> ref_texture;
struct dxRenderDeviceRender
{
	struct R { CTexture* _CreateTexture(LPCSTR name) { return CTexture::named(name); } } r;
	R* Resources = &r;
	static dxRenderDeviceRender& Instance() { static dxRenderDeviceRender one; return one; }
};
struct CRT : Named
{
	ID3D11RenderTargetView* pRT = nullptr;
	u32 dwWidth = 0, dwHeight = 0;
	static CRT* named(LPCSTR name, u32 w = 1, u32 h = 1, D3DFORMAT format = D3DFMT_R32F)
	{
		Named*& t = g_side->names[name];
		if (t) return (CRT*)t;
		CRT* rt = new CRT;
		t = rt, rt->name = name, rt->dwWidth = w, rt->dwHeight = h;
		rt->pRT = new ID3D11RenderTargetView, rt->pRT->name = name;
		make(1005, [&] { g_side->text(name), note(w, h, format); });
		return rt;
	}
	~CRT() { _RELEASE(pRT); }
};
typedef ref<CRT> ref_rt;

// Shaders

#include "gen/cpp/effects.h"
struct IBlender { u32 effect; };
struct CBlender_Effect { IBlender b; CBlender_Effect(RenderEffect e) : b{u32(e)} {} IBlender* get() { return &b; } };
struct ShaderElement
{
	u32 holders = 0, id;
	struct Textures { u32 id; u32 find_texture_stage(const shared_str& name) const { u32 h = id; for (char c : name.s) h = h * 31 + c; return h % 8; } };
	struct Pass { Textures t; Textures* T = &t; };
	Pass pass;
	Pass* passes[1] = {&pass};
	ShaderElement(u32 n) : id(n), pass{{n}} {}
};
typedef ShaderElement::Textures STextureList;
typedef ref<ShaderElement> ref_selement;
struct Shader { u32 holders = 0; ref_selement E[6]; };
struct ref_shader : ref<Shader>
{
	void create(IBlender* b, LPCSTR texture)
	{
		if (strcmp(texture, "null")) abort();
		set(new Shader);
		for (u32 i = 0; i < 6; ++i) p->E[i] = new ShaderElement(b->effect * 10 + i);
	}
	void create(LPCSTR shader, LPCSTR texture) { set(new Shader); make(1006, [&] { g_side->text(shader), g_side->text(texture); }); }
};

// Drawing

struct D3DVERTEXELEMENT9 { u16 stream, at; u8 type, method, usage, index; };
enum { D3DDECLTYPE_FLOAT3 = 2, D3DDECLMETHOD_DEFAULT = 0, D3DDECLUSAGE_POSITION = 0, D3DDECLUSAGE_TEXCOORD = 5 };
#define D3DDECL_END() {0xFF, 0, 17, 0, 0, 0}
inline u32 D3DXGetDeclVertexSize(const D3DVERTEXELEMENT9* d, u32) { u32 n = 0; for (; d->stream != 0xFF; ++d) n = d->at + 12; return n; }
struct SGeometry
{
	u32 holders = 0;
	std::vector<D3DVERTEXELEMENT9> form;
	ID3D11Buffer *corners, *indices;
	static SGeometry* named(const D3DVERTEXELEMENT9*, ID3D11Buffer*, ID3D11Buffer*);
};
struct ref_geom : ref<SGeometry>
{
	using ref<SGeometry>::operator=;
	void create(const D3DVERTEXELEMENT9* d, ID3D11Buffer* corners, ID3D11Buffer* indices)
	{
		SGeometry* g = new SGeometry{};
		for (; d->stream != 0xFF; ++d) g->form.push_back(*d);
		g->corners = corners, g->indices = indices;
		set(g);
	}
};
struct Backend
{
	struct { Fmatrix m_v, m_p; } xforms;
	SGeometry* geometry = nullptr;
	void set_RT(ID3D11RenderTargetView* v, u32 i = 0) { g_side->target[i] = name_of(v); }
	void set_ZB(ID3D11DepthStencilView* v) { g_side->depth = name_of(v); }
	void set_Element(ShaderElement* e) { g_side->shader = e->id, g_side->bound.clear(); }
	void set_Element(ref_selement& e) { set_Element(&*e); }
	void set_xform_world(const Fmatrix& m) { g_side->world = m; }
	void set_Geometry(SGeometry* g) { geometry = g; }
	void set_Geometry(ref_geom& g) { set_Geometry(&*g); }
	void constant(const shared_str& name, u32 at, const void* v, u32 bytes) { note(2000, g_side->shader, at), g_side->text(name.s), g_side->words(v, bytes); }
	template <class T> void set_c(const shared_str& name, const T& v) { static_assert(sizeof v >= 4 && !std::is_same<T, double>::value, ""); constant(name, 0, &v, sizeof v); }
	void set_c(const shared_str& name, float x, float y, float z, float w) { const float v[] = {x, y, z, w}; constant(name, 0, v, sizeof v); }
	void set_ca(const shared_str& name, u32 at, const Fvector4& v) { constant(name, at, &v, sizeof v); }
	void Render(u32 kind, u32 first, u32 count) { draw(false, kind, first, count, 0, 0, 0); }
	void Render(u32 kind, u32 base, u32 first, u32 corners, u32 index, u32 count) { draw(true, kind, first, count, base, corners, index); }
	void draw(bool indexed, u32 kind, u32 first, u32 count, u32 base, u32 corners, u32 index)
	{
		SideState& s = *g_side;
		note(3000, indexed, kind, first, count, base, corners, index, s.shader);
		for (auto& t : s.target) s.text(t);
		s.text(s.depth);
		s.words(s.viewport, sizeof s.viewport), s.words(&s.world, sizeof s.world);
		for (auto& b : s.bound) note(b.first), s.text(b.second);
		for (auto& t : s.shown) s.text(t.first), s.text(t.second);
		s.words(geometry->form.data(), geometry->form.size() * sizeof(D3DVERTEXELEMENT9));
		const u32 stride = D3DXGetDeclVertexSize(geometry->form.size() == 1 ? position : position_and_cell, 0);
		const auto& c = geometry->corners->data;
		note(u32(c.size()) / stride);
		u32 h = 0; // of all corners, but the first ones are there as they are
		for (u8 b : c) h = h * 16777619 ^ b;
		note(h), s.words(c.data(), 24);
		if (!indexed) return;
		h = 0;
		for (u8 b : geometry->indices->data) h = h * 16777619 ^ b;
		note(h);
	}
	static const D3DVERTEXELEMENT9 position[2], position_and_cell[3];
};
extern Backend RCache;
struct KeptTargets {};
struct XrRsTargetHost {}; // not asked for: ../fog_volume/drawn.inc makes them
inline XrRsTargetHost target_host() { return {}; }
struct CRenderTarget : KeptTargets
{
	ref_rt rt_Generic_0, rt_Generic_0_r;
	struct Depth { ID3D11DepthStencilView* pZRT; } depth;
	Depth* rt_MSAADepth = &depth;
	void u_setrt(const ref_rt& a, const std::nullptr_t&, const std::nullptr_t&, ID3D11DepthStencilView* z)
	{
		RCache.set_RT(a->pRT, 0), RCache.set_RT(nullptr, 1), RCache.set_RT(nullptr, 2), RCache.set_ZB(z);
		g_side->size[0] = a->dwWidth, g_side->size[1] = a->dwHeight;
	}
	void u_setrt(const ref_rt& a, int, int, ID3D11DepthStencilView* z) { u_setrt(a, nullptr, nullptr, z); }
};
struct Implementation
{
	CRenderTarget* Target;
	struct { bool volumetricfog, dx10_msaa; } o;
	void rmNormal() { const float v[] = {0, 0, float(g_side->size[0]), float(g_side->size[1]), 0, 1}; memcpy(g_side->viewport, v, sizeof v); }
};
extern Implementation RImplementation;

// The world

struct IPhysicsGeometry
{
	bool fluids; Fmatrix place; Fvector size;
	bool collide_fluids() const { return fluids; }
	void get_Box(Fmatrix& m, Fvector& s) const { m = place, s = size; }
};
struct IPhysicsElement
{
	Fvector center, turn, move; std::vector<IPhysicsGeometry> shapes;
	const Fvector& mass_Center() const { return center; }
	void get_AngularVel(Fvector& v) const { v = turn; }
	void get_LinearVel(Fvector& v) const { v = move; }
	u16 numberOfGeoms() const { return u16(shapes.size()); }
	const IPhysicsGeometry* geometry(u16 i) const { return &shapes[i]; }
};
struct IPhysicsShell
{
	std::vector<IPhysicsElement> elements;
	u16 get_ElementsNumber() const { return u16(elements.size()); }
	const IPhysicsElement& Element(u16 i) const { return elements[i]; }
};
struct IObjectPhysicsCollision
{
	const IPhysicsShell* shell = nullptr; const IPhysicsElement* element = nullptr;
	const IPhysicsShell* physics_shell() const { return shell; }
	const IPhysicsElement* physics_character() const { return element; }
};
struct CObject { const IObjectPhysicsCollision* collision; const IObjectPhysicsCollision* physics_collision() const { return collision; } };
struct LampColor { float r, g, b; };
struct XrRsLamp { Fvector position; float range; LampColor color; bool fixed; };
struct light { struct { bool bStatic; } flags; Fvector position; float range; LampColor color; const XrRsLamp* own; }; // own: the same for the engine of now
struct ISpatial { CObject* object; light* lamp; CObject* dcast_CObject() { return object; } void* dcast_Light() { return lamp; } };
typedef std::shared_ptr<ISpatial> ISpatialShared;
enum { STYPE_LIGHTSOURCE = 1, STYPE_RENDERABLE = 2 };
struct Space
{
	std::vector<ISpatialShared> lamps, things;
	void q_box(xr_vector<ISpatialShared>& out, u32 flags, u32 type, const Fvector& center, const Fvector& size)
	{
		out.clear();
		if (type == STYPE_LIGHTSOURCE) return; // lamps are in a space of their own, so none was ever found here
		note(4000, flags, type), g_side->words(&center, 12), g_side->words(&size, 12);
		out = things;
	}
};
extern Space* g_SpatialSpace;
struct CEnvDescriptor { Fvector4 hemi_color; Fvector ambient; float far_plane; };
struct PersistentStub { struct E { CEnvDescriptor* CurrentEnv; } e; E& Environment() { return e; } };
extern PersistentStub* g_pGamePersistent;
struct TheDevice { u32 dwWidth, dwHeight; float fTimeGlobal, ViewportNear; };
extern TheDevice g_device;
#undef Device
#define Device g_device
#define VIEWPORT_NEAR Device.ViewportNear

// Files

typedef std::map<std::string, std::string> Settings; // "section.line"
extern std::vector<Settings> g_profiles;
struct FilesStub { void update_path(char* out, const char* folder, const char* name) { strcat(strcpy(out, folder), name); } };
extern FilesStub FS;
struct CInifile
{
	const Settings& all;
	CInifile(const char* file, int a, int b, int c) : all(g_profiles.at(atoi(strrchr(file, '$') + 1))) { if (!a || !b || c) abort(); }
	bool line_exist(const char* s, const char* n) const { return all.count(std::string(s) + "." + n); }
	const char* r_string(const char* s, const char* n) const
	{
		auto i = all.find(std::string(s) + "." + n);
		if (i == all.end()) fprintf(stderr, "no %s in %s\n", n, s), abort();
		return i->second.c_str();
	}
	float r_float(const char* s, const char* n) const { return float(atof(r_string(s, n))); }
	u32 r_u32(const char* s, const char* n) const { return u32(atoi(r_string(s, n))); }
	bool r_bool(const char* s, const char* n) const
	{
		const char* t = r_string(s, n);
		for (const char* yes : {"on", "yes", "true", "1"}) if (!strcasecmp(t, yes)) return true;
		return false;
	}
	int r_token(const char* s, const char* n, const xr_token* t) const
	{
		const char* text = r_string(s, n);
		for (; t->name; ++t) if (!strcasecmp(t->name, text)) return t->id;
		return 0;
	}
	Fvector r_fvector3(const char* s, const char* n) const { Fvector v = {0, 0, 0}; sscanf(r_string(s, n), "%f,%f,%f", &v.x, &v.y, &v.z); return v; }
};
struct IReader
{
	const std::vector<u8>& d; size_t at = 0;
	void r_string(xr_string& s) { s = (const char*)&d[at], at += s.size() + 1; }
	void r(void* out, u32 bytes) { if (at + bytes > d.size()) abort(); memcpy(out, d.data() + at, bytes), at += bytes; }
	u32 r_u32() { u32 v; r(&v, 4); return v; }
	void* pointer() const { return (void*)(d.data() + at); }
	void advance(int n) { at += n; if (at > d.size()) abort(); }
};
enum { MT_3DFLUIDVOLUME = 14 };
struct dxRender_Visual;
extern "C" void xr_rs_model_begin(dxRender_Visual*);
extern "C" void xr_rs_model_end(dxRender_Visual*);
struct dxRender_Visual // as IRenderVisual, which belongs to Rust
{
	u32 flags;
	u32 Type;
	struct { Fsphere sphere; Fbox box; u32 more[3]; } vis;
	u32 own[33];
	ref_shader shader; // the rig's
	dxRender_Visual() { static_assert(offsetof(dxRender_Visual, shader) == 200, "differs from IRenderVisual"); xr_rs_model_begin(this); }
	virtual ~dxRender_Visual() { xr_rs_model_end(this); }
	void set_shader(const ref_shader& s) { shader = s; }
	virtual void Load(const char*, IReader*, u32) {}
	virtual void Render(float) {}
	virtual void Copy(dxRender_Visual*) {}
	virtual void Release() {}
};
inline void note_visual(const dxRender_Visual& v) { make(5000, [&] { note(v.Type), g_side->words(&v.vis, 40); }); }

struct Side
{
	SideState state;
	virtual ~Side() {}
	virtual void create() = 0;
	virtual void screen() = 0;
	virtual void destroy() = 0;
	virtual bool load(IReader& r) = 0;
	virtual void draw(u32 n) = 0;
	virtual void clear() = 0;
};
Side* new_side_plain();
Side* new_side_engine();
