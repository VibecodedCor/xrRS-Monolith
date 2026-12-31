// Reads made-up level.geom files with the C++ from before and with Rust, and compares all that is kept and all that
// goes to the graphics card.
#include <algorithm>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <random>
#include <string>
#include <vector>
#include <alloca.h>
typedef uint32_t u32; typedef int32_t s32; typedef uint8_t u8; typedef uint16_t u16; typedef const char* LPCSTR; typedef int BOOL; typedef u8 BYTE; typedef int HRESULT;
#define IC inline
#define VERIFY(...)
struct Stopped { std::string why; };
#define R_ASSERT2(x, why) if (!(x)) throw Stopped{why}
template <class T> struct xr_vector : std::vector<T> { void clear_not_free() { this->clear(); } };
#define MAXD3DDECLLENGTH 64
struct D3DVERTEXELEMENT9 { u16 Stream, Offset; u8 Type, Method, Usage, UsageIndex; };
struct VertexDeclarator : std::vector<D3DVERTEXELEMENT9> { D3DVERTEXELEMENT9* begin() { return data(); } };
struct FSlideWindow { u32 offset; u16 num_tris, num_verts; };
struct FSlideWindowItem { FSlideWindow* sw = 0; u32 count = 0; u32 reserved[4]{}; };
template <class T> T* xr_alloc(u32 n) { return (T*)malloc(n * sizeof(T) + 1); }
#define xr_free(p) free(p)
#define _alloca alloca

u32 D3DXGetDeclLength(const D3DVERTEXELEMENT9* d) { u32 n = 0; while (d[n].Stream != 0xFF) ++n; return n; }
u32 D3DXGetDeclVertexSize(const D3DVERTEXELEMENT9* d, u32 stream)
{
	u32 most = 0;
	for (; d->Stream != 0xFF; ++d)
	{
		if (d->Stream != stream) continue;
		u32 size = 0;
		switch (d->Type) // as in the documentation of D3DDECLTYPE
		{
		case 0: size = 4; break; case 1: size = 8; break; case 2: size = 12; break; case 3: size = 16; break; // FLOAT1 to 4
		case 4: case 5: case 6: size = 4; break; // D3DCOLOR, UBYTE4, SHORT2
		case 7: size = 8; break; // SHORT4
		case 8: case 9: size = 4; break; // UBYTE4N, SHORT2N
		case 10: size = 8; break; // SHORT4N
		case 11: size = 4; break; // USHORT2N
		case 12: size = 8; break; // USHORT4N
		case 13: case 14: case 15: size = 4; break; // UDEC3, DEC3N, FLOAT16_2
		case 16: size = 8; break; // FLOAT16_4
		}
		most = std::max(most, d->Offset + size);
	}
	return most;
}

static std::vector<std::string> g_said;
static void say(LPCSTR line) { g_said.push_back(line); }
static void Msg(LPCSTR f, ...) { char s[300]; va_list a; va_start(a, f); vsnprintf(s, sizeof s, f, a); va_end(a); say(s); }

// The graphics card
static int g_alive;
struct ID3D11Buffer
{
	virtual HRESULT QueryInterface(const void*, void**) { abort(); }
	virtual u32 AddRef() { return ++count; }
	virtual u32 Release() { u32 left = --count; if (!left) --g_alive, delete this; return left; }
	virtual ~ID3D11Buffer() {}
	u32 count = 1, use = 0;
	std::vector<u8> bytes;
};
typedef ID3D11Buffer ID3DVertexBuffer, ID3DIndexBuffer;
struct Desc { u32 size, usage, bind, access, misc, stride; };
struct Contents { const void* data; u32 a, b; };
struct Device
{
	virtual HRESULT QueryInterface(const void*, void**) { abort(); }
	virtual u32 AddRef() { abort(); }
	virtual u32 Release() { abort(); }
	virtual HRESULT CreateBuffer(const Desc* d, const Contents* c, ID3D11Buffer** to)
	{
		if (!d->size) return *to = nullptr, -1; // as Direct3D does
		if (d->usage || d->access || d->misc || d->stride || c->a || c->b) abort();
		*to = new ID3D11Buffer, ++g_alive;
		(*to)->use = d->bind, (*to)->bytes.assign((const u8*)c->data, (const u8*)c->data + d->size);
		return 0;
	}
} g_device;
namespace dx10BufferUtils
{
	HRESULT make(ID3D11Buffer** to, const void* p, u32 size, u32 use) { Desc d = {size, 0, use}; Contents c = {p}; return g_device.CreateBuffer(&d, &c, to); }
	HRESULT CreateVertexBuffer(ID3DVertexBuffer** to, const void* p, u32 size) { return make(to, p, size, 1); }
	HRESULT CreateIndexBuffer(ID3DIndexBuffer** to, const void* p, u32 size) { return make(to, p, size, 2); }
}
struct dxRenderDeviceRender { struct All { void Evict() {} } all, *Resources = &all; static dxRenderDeviceRender& Instance() { static dxRenderDeviceRender d; return d; } };

enum { fsL_VB = 9, fsL_IB = 10, fsL_SWIS = 11 };
struct CStreamReader // over a file in memory
{
	const u8* data; u32 size, at = 0;
	bool find_chunk(u32 id, u32* from = 0, u32* length = 0)
	{
		for (u32 p = 0; p + 8 <= size;)
		{
			const u32 kind = *(u32*)(data + p), n = *(u32*)(data + p + 4);
			if (kind == id) { if (from) *from = p + 8, *length = n; return n != 0; }
			p += 8 + n;
		}
		return false;
	}
	CStreamReader* open_chunk(u32 id) { u32 from, n; return find_chunk(id, &from, &n) ? new CStreamReader{data + from, n} : nullptr; }
	void close() { delete this; }
	// The file goes on after a chunk, so a format near the end of one can be read whole.
	void r(void* to, u32 n) { memcpy(to, data + at, n), at += n; }
	void advance(int n) { at += n; }
	u32 r_u32() { u32 v; r(&v, 4); return v; }
};
struct CRender
{
	xr_vector<FSlideWindowItem> SWIs;
	xr_vector<VertexDeclarator> nDC, xDC;
	xr_vector<ID3DVertexBuffer*> nVB, xVB;
	xr_vector<ID3DIndexBuffer*> nIB, xIB;
	void LoadBuffers(CStreamReader* fs, BOOL alternative);
	void LoadSWIs(CStreamReader* fs);
};
#include "gen/plain.inc"
struct XrRsGeometry;
extern "C" // only there for rigs
{
	XrRsGeometry* xr_rs_rig_geometry_load(const u8* file, size_t size, Device* device, void (*say)(LPCSTR line)); // null if it is damaged
	void xr_rs_rig_geometry_free(XrRsGeometry* geometry);
	// Null if there is no such number
	ID3DVertexBuffer* xr_rs_rig_geometry_vertices(const XrRsGeometry& geometry, u32 number, const D3DVERTEXELEMENT9*& format);
	ID3DIndexBuffer* xr_rs_rig_geometry_indices(const XrRsGeometry& geometry, u32 number);
	const FSlideWindowItem* xr_rs_rig_geometry_levels(const XrRsGeometry& geometry, u32 number);
}

typedef std::vector<u8> Bytes;
static void number(Bytes& to, u32 v) { to.insert(to.end(), (u8*)&v, (u8*)(&v + 1)); }
static void chunk(Bytes& to, u32 id, const Bytes& what) { number(to, id), number(to, u32(what.size())), to.insert(to.end(), what.begin(), what.end()); }

static size_t g_compared;
static bool same(const ID3D11Buffer* a, const ID3D11Buffer* b)
{
	if (!a || !b) return a == b;
	return g_compared += a->bytes.size(), a->use == b->use && a->bytes == b->bytes;
}

int main(int argc, char** argv)
{
	const u32 rounds = atoi(argv[1]), seed = atoi(argv[2]);
	std::mt19937 r(seed);
	const auto one = [&](u32 of) { return u32(r() % of); };
	const auto junk = [&](Bytes& to, u32 n) { while (n--) to.push_back(u8(r())); };
	u32 damaged = 0, windows = 0;
	for (u32 round = 0; round < rounds; ++round)
	{
		Bytes file, part;
		std::vector<std::pair<u32, Bytes>> chunks;
		number(part, one(5));
		for (u32 i = *(u32*)part.data(); i--;)
		{
			D3DVERTEXELEMENT9 d[65];
			const u32 n = one(20) ? one(8) : one(65);
			for (u32 k = 0; k < n; ++k) d[k] = {u16(one(6) ? 0 : 1), u16(one(60)), u8(one(18)), 0, u8(one(11)), u8(one(8))};
			d[n] = {0xFF, 0, 17, 0, 0, 0};
			part.insert(part.end(), (u8*)d, (u8*)(d + n + 1));
			const u32 count = one(8) ? one(200) : 0;
			number(part, count), junk(part, count * D3DXGetDeclVertexSize(d, 0));
		}
		chunks.emplace_back(fsL_VB, part), part.clear();
		number(part, one(5));
		for (u32 i = *(u32*)part.data(); i--;) { const u32 count = one(8) ? one(3000) : 0; number(part, count), junk(part, count * 2); }
		chunks.emplace_back(fsL_IB, part), part.clear();
		if (one(4))
		{
			number(part, one(6));
			for (u32 i = *(u32*)part.data(); i--;) { junk(part, 16); const u32 count = one(9); number(part, count), junk(part, count * 8); }
			chunks.emplace_back(fsL_SWIS, part), part.clear();
		}
		for (u32 i = one(3); i--;) junk(part, one(50)), chunks.emplace_back(20 + i, part), part.clear();
		std::shuffle(chunks.begin(), chunks.end(), r);
		const bool lacks = !one(10);
		if (lacks) chunks.erase(std::find_if(chunks.begin(), chunks.end(), [&](auto& c) { return c.first == u32(fsL_VB); }));
		for (auto& c : chunks) chunk(file, c.first, c.second);
		const u32 length = u32(file.size());
		file.resize(length + 600);

		const auto fail = [&](LPCSTR what) { printf("round %u of seed %u DIFFERS: %s\n", round, seed, what); exit(1); };
		CRender old;
		bool stopped = false;
		g_said.clear();
		CStreamReader stream = {file.data(), length};
		try { old.LoadBuffers(&stream, false), old.LoadSWIs(&stream); } catch (Stopped&) { stopped = true; }
		const auto said = g_said;
		g_said.clear();
		XrRsGeometry* now = xr_rs_rig_geometry_load(file.data(), length, &g_device, say);
		if (stopped != !now) fail("whether it can be read");
		if (stopped != lacks) fail("the rig itself");
		damaged += stopped;
		if (now)
		{
			if (said != g_said) fail("log");
			for (u32 i = 0; i < old.nDC.size(); ++i)
			{
				const D3DVERTEXELEMENT9* f;
				auto* vertices = xr_rs_rig_geometry_vertices(*now, i, f);
				if (memcmp(f, old.nDC[i].data(), old.nDC[i].size() * 8)) fail("format");
				if (!same(old.nVB[i], vertices)) fail("vertices");
			}
			for (u32 i = 0; i < old.nIB.size(); ++i) if (!same(old.nIB[i], xr_rs_rig_geometry_indices(*now, i))) fail("indices");
			for (u32 i = 0; i < old.SWIs.size(); ++i)
			{
				const auto *a = &old.SWIs[i], *b = xr_rs_rig_geometry_levels(*now, i);
				if (a->count != b->count || memcmp(a->reserved, b->reserved, 16) || memcmp(a->sw, b->sw, a->count * 8)) fail("windows of trees");
				++windows;
			}
			const D3DVERTEXELEMENT9* f;
			if (xr_rs_rig_geometry_vertices(*now, u32(old.nVB.size()), f) || f || xr_rs_rig_geometry_indices(*now, u32(old.nIB.size())) ||
				xr_rs_rig_geometry_levels(*now, u32(old.SWIs.size()))) fail("how many");
			// A model goes on using a buffer after the level
			ID3D11Buffer* kept = xr_rs_rig_geometry_vertices(*now, 0, f);
			if (kept) kept->AddRef();
			xr_rs_rig_geometry_free(now);
			if (kept && kept->count != 1) fail("buffer that is used on");
			if (kept) kept->Release();
		}
		for (auto* list : {&old.nVB, &old.nIB}) for (auto* b : *list) if (b) b->Release();
		for (auto& s : old.SWIs) free(s.sw);
		if (g_alive) fail("buffers that nobody frees");
	}
	xr_rs_rig_geometry_free(nullptr);
	printf("seed %u: %u files, %u damaged, %zu bytes and %u windows compared\n", seed, rounds, damaged, g_compared, windows);
}
