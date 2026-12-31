// The code under test, once as it was and once as the game has it. See side_*.cpp.
#define private public
#include "buffer.h"
typedef resptr_core<dx10ConstantBuffer, resptr_base<dx10ConstantBuffer>> ref_cbuffer;
#ifdef XR_USE_RUST
struct R_constant_setup;
#else
class R_constant_setup;
#endif
#include "constant.h"
#ifndef XR_USE_RUST
#include "buffer_impl.h"
#include "setup.h"
#endif
#include "slots.h"
struct R_constant_table
{
	xr_vector<ref_constant> table;
	void tell() const;
	R_constant* get(LPCSTR name)
	{
		for (auto& c : table) if (c->name.c_str() && !strcmp(c->name.c_str(), name)) return c.p;
		return nullptr;
	}
};
struct R_bus_object { void map(R_constant* C, ShaderBus::lane* l) { g_log->push_back(text("object: %s %s", C->name.c_str(), l->id.c_str())); } };
struct CBackend
{
	enum { MaxCBuffers = 14, mtMaxPixelShaderTextures = 128, mtMaxVertexShaderTextures = 16, mtMaxGeometryShaderTextures = 16, mtMaxComputeShaderTextures = 128 };
	R_xforms xforms;
	R_tree tree;
	R_hemi hemi;
	R_LOD LOD;
	R_bus_object bus_object;
	ref_cbuffer m_aVertexConstants[MaxCBuffers];
	ref_cbuffer m_aPixelConstants[MaxCBuffers];
	ref_cbuffer m_aGeometryConstants[MaxCBuffers];
	ref_cbuffer m_aHullConstants[MaxCBuffers];
	ref_cbuffer m_aDomainConstants[MaxCBuffers];
	ref_cbuffer m_aComputeConstants[MaxCBuffers];
	void set_xform(u32, const Fmatrix&) {}
	void set_c(R_constant* C, const Fmatrix& A);
	void set_c(R_constant* C, const Fvector4& A);
	void set_c(R_constant* C, float A);
	void set_c(R_constant* C, int A);
	void set_c(R_constant* C, float x, float y, float z, float w) { set_c(C, Fvector4().set(x, y, z, w)); }
	void set_c_bytes(R_constant* C, const void* data, u32 bytes);
};
extern CBackend RCache;
#ifndef XR_USE_RUST
#include "cache.h"
static R_constants constants;
void CBackend::set_c(R_constant* C, const Fmatrix& A) { if (C) constants.set(C, A); }
void CBackend::set_c(R_constant* C, const Fvector4& A) { if (C) constants.set(C, A); }
void CBackend::set_c(R_constant* C, float A) { if (C) constants.set(C, A); }
void CBackend::set_c_bytes(R_constant* C, const void* data, u32 bytes) { if (C) constants.set_bytes(C, data, bytes); }
#endif
#undef private
static struct { void BindAlphaRef(R_constant* C) { g_log->push_back(text("alpha: %s", C->name.c_str())); } } StateManager;
static struct Resources
{
	CTexture* _CreateTexture(LPCSTR n) { return new CTexture{n}; }
#ifndef XR_USE_RUST
	xr_vector<std::pair<shared_str, R_constant_setup*>> v_constant_setup;
	void RegisterConstantSetup(LPCSTR name, R_constant_setup* s) { v_constant_setup.push_back({shared_str(name), s}); }
#endif
} the_resources, *DEV = &the_resources;
struct CBlender_Compile
{
	R_constant_table ctable;
	STextureList passTextures;
#ifdef XR_USE_RUST
	const R_constant_setup* detail_scaler;
#else
	R_constant_setup* detail_scaler;
	void r_Constant(LPCSTR name, R_constant_setup* s);
	void SetMapping();
#endif
};
#ifdef XR_USE_RUST
#include "constants_hook.h"
#include "values_hook.h"
#else
#include "bind.inc"
#endif
CBackend RCache;
#ifndef XR_USE_RUST
#include "cache.inc"
#endif
#include "xform.inc"
#include "values.inc"
R_tree::R_tree() { memset((void*)this, 0, sizeof(*this)); }
R_hemi::R_hemi() { memset((void*)this, 0, sizeof(*this)); }
R_LOD::R_LOD() { c_LOD = nullptr; }
dx10ConstantBuffer::dx10ConstantBuffer(ID3DShaderReflectionConstantBuffer* t) : m_bChanged(false), m_uiBufferSize(t->size), m_pBufferData(calloc(1, t->size)) {}
dx10ConstantBuffer::~dx10ConstantBuffer() { free(m_pBufferData); }
#ifdef XR_USE_RUST
static const R_constant_setup* scales[4];
#else
#include "more.inc"
static cl_dt_scaler* scales[4];
#endif

struct TheSide : Side
{
	std::vector<std::unique_ptr<dx10ConstantBuffer>> buffers;
	std::vector<std::unique_ptr<R_constant>> own;
	CBlender_Compile C;
	TheSide()
	{
		for (u32 i = 0; i < Buffers; ++i)
		{
			ID3DShaderReflectionConstantBuffer t{BufferSize};
			buffers.emplace_back(new dx10ConstantBuffer(&t));
		}
		ref_cbuffer* const tables[] = {RCache.m_aPixelConstants, RCache.m_aVertexConstants, RCache.m_aGeometryConstants, RCache.m_aHullConstants, RCache.m_aDomainConstants, RCache.m_aComputeConstants};
		for (u32 k = 0; k < 6; ++k) for (u32 i = 0; i < 14; ++i) tables[k][i].p = buffers[(k * 3 + i) % Buffers].get();
#ifndef XR_USE_RUST
		Resources* RM = DEV;
#include "register.inc"
#endif
	}
	void matrices(const std::vector<Fmatrix>& six) override
	{
		R_xforms& x = RCache.xforms;
		x.unmap();
		x.set_W(six[0]), x.set_V(six[1]), x.set_P(six[2]), x.set_W_prev(six[3]), x.set_V_prev(six[4]), x.set_P_prev(six[5]);
	}
	void table(const std::vector<ConstantSpec>& specs, const std::vector<u32>& pictures) override
	{
		own.clear();
		C.ctable.table.clear();
		C.passTextures.clear();
		for (u32 p : pictures) C.passTextures.push_back({p, ref_texture(new CTexture{"its own"})});
		for (const ConstantSpec& s : specs)
		{
			own.emplace_back(new R_constant);
			R_constant& c = *own.back();
			if (!s.name.empty()) c.name = shared_str(s.name.c_str());
			c.type = s.type, c.destination = s.destination, c.dimension = s.dimension, c.return_type = s.return_type, c.components = s.components, c.used = s.used;
			R_constant_load* const loads[] = {&c.ps, &c.vs, &c.gs, &c.hs, &c.ds, &c.cs};
			for (u32 k = 0; k < 6; ++k) loads[k]->index = s.index[k], loads[k]->cls = s.cls, loads[k]->size = s.size;
			c.samp.index = u16(s.place);
			ref_constant r;
			r.p = &c;
			C.ctable.table.push_back(r);
		}
	}
	void fog() override
	{
#ifdef XR_USE_RUST
		map_fog_constants(C.ctable);
#else
#include "fog.inc"
#endif
	}
	void map(int detail) override
	{
		C.detail_scaler = detail < 0 ? nullptr : scales[detail];
#ifdef XR_USE_RUST
		map_constants(C.ctable, C.passTextures, C.detail_scaler);
#else
		C.SetMapping();
#endif
	}
	void scale(int detail, float by) override
	{
#ifdef XR_USE_RUST
		scales[detail] = xr_rs_values_scale(scales[detail], by);
#else
		if (scales[detail]) scales[detail]->scale = by;
		else scales[detail] = xr_new<cl_dt_scaler>(by);
#endif
	}
	void tell() override
	{
		// as set_Constants
		RCache.xforms.unmap();
		memset((void*)&RCache.tree, 0, sizeof(R_tree)), memset((void*)&RCache.hemi, 0, sizeof(R_hemi));
		RCache.LOD.unmap();
#ifdef XR_USE_RUST
		C.ctable.tell();
#else
		for (auto& c : C.ctable.table) if (c->handler) c->handler->setup(c.p);
#endif
	}
	const void* giver(u32 constant) override { return own[constant]->handler; }
	void state(std::vector<u32>& out) override
	{
		const auto place = [&](const R_constant* c)
		{
			for (u32 i = 0; i < own.size(); ++i) if (own[i].get() == c) return i;
			return c ? 0xBADu : ~0u;
		};
		const auto numbers = [&](const void* f, size_t n) { const u32* x = (const u32*)f; for (size_t i = 0; i < n; ++i) out.push_back((x[i] & 0x7FFFFFFF) > 0x7F800000 ? 0x7FC00000 : x[i]); };
		R_xforms& x = RCache.xforms;
		R_constant** slots = &x.c_w;
		for (u32 i = 0; i < 13; ++i) out.push_back(place(slots[i]));
		slots = &RCache.tree.c_m_xform_v;
		for (u32 i = 0; i < 8; ++i) out.push_back(place(slots[i]));
		slots = &RCache.hemi.c_pos_faces;
		for (u32 i = 0; i < 5; ++i) out.push_back(place(slots[i]));
		out.push_back(place(RCache.LOD.c_LOD));
		numbers(&x.m_w, 13 * 16);
		for (auto& b : buffers)
		{
			const size_t from = out.size();
			numbers(b->m_pBufferData, BufferSize / 4);
			// Not a number can have several forms, of which one can be new for one side only.
			const bool odd = std::find(out.begin() + from, out.end(), 0x7FC00000u) != out.end();
			out.push_back(odd ? 2 : b->m_bChanged);
			b->m_bChanged = false;
		}
	}
	void pictures(Log& out) override { for (auto& t : C.passTextures) out.push_back(text("picture %u %s", t.first, t.second.name.c_str())); }
	bool fits(u32 place) override { return bus_slot_fits(place); }
};
