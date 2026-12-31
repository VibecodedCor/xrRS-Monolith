// What the models in Rust (src/graphics/model) ask of C++, for rigs: a graphics card with buffers, shaders and geometry that
// are only counted, files, and a level. A rig changes what it needs in the_models. Expects the engine's xr_rs_model.h.
#pragma once
#include <functional>
#include <map>
#include <string>
#include <vector>
#include <sys/wait.h>
#include <unistd.h>
#include "model_files.h"
#include "model_host.h"


namespace models
{
struct Buffer // as ID3D11Buffer
{
	virtual long QueryInterface(const void*, void**) { abort(); }
	virtual u32 AddRef() { return ++count; }
	virtual u32 Release();
	virtual void device() { abort(); }
	virtual void data_1() { abort(); }
	virtual void data_2() { abort(); }
	virtual void data_3() { abort(); }
	virtual void type() { abort(); }
	virtual void priority_1() { abort(); }
	virtual void priority_2() { abort(); }
	virtual void GetDesc(u32* to) { memset(to, 0, 24), to[0] = u32(bytes.size()), to[2] = use; }
	u32 count = 1, use = 0, number = 0;
	Bytes bytes;
};
struct Shader
{
	int count = 1;
	void* elements[6] = {}; // up to here as the engine's
	std::string name, textures; // or that of the level
	int skinning, level;
	bool hud, marks[2];
	int pins;
	u32 number;
};
struct Geometry // as SGeometry, for XrRsDrawFields::geometry = 0
{
	const void* declaration;
	Buffer *vertices, *indices;
	u32 stride = 0;
	int count = 1;
	std::vector<Element> format;
};

struct All
{
	int buffers = 0, shaders = 0, geometries = 0; // that are alive
	std::vector<Buffer*> made; // all buffers so far
	XrRsGeometry* level[2] = {};
	bool in_hand = false, drawing = false;
	std::map<std::string, Bytes> files;
	void* declaration[4] = {}; // of a geometry
	std::vector<Shader*> all_shaders;

	std::function<IRenderVisual*(u32)> make = [](u32) { return new IRenderVisual; };
	std::function<void(IRenderVisual*)> remove = [](IRenderVisual* v) { delete v; }, know = [](auto...) {};
	// Of those with bones
	std::function<void(const std::string&)> settings = [](auto...) {}; // each text that was read
	std::function<bool(IUpdateTracksCallback*, float, IKinematicsAnimated*)> instead = [](IUpdateTracksCallback* game, float seconds, IKinematicsAnimated* K) { return (*game)(seconds, *K); };
	std::function<void(IBlendDestroyCallback*, CBlend*)> ended = [](IBlendDestroyCallback* game, CBlend* blend) { game->BlendDestroy(*blend); };
	u32 random = 0; // CRandom
	XrRsMoment now = {1, 1};
	XrRsHands hands = {nullptr, false};
	int settings_alive = 0, locks = 0;
	std::function<SGeometry*()> own_geometry; // made elsewhere, and not counted
	std::function<void(Shader*)> shader_made = [](auto...) {};
	std::function<bool(LPCSTR, const std::function<void(const void*, u32)>&)> file; // else those above
	std::function<const XrRsGeometry*(bool positions)> level_geometry; // else that above
	std::function<Shader*(u32 number)> level_shader; // counted for who asks. Else one that is made up
} inline the_models;

inline u32 Buffer::Release()
{
	const u32 left = --count;
	if (!left) --the_models.buffers, bytes.clear(); // the memory stays, to see who uses it later
	return left;
}

struct Desc { u32 size, usage, bind, access, misc, stride; };
struct Contents { const void* data; u32 row, slice; };
struct Card // as ID3D11Device
{
	virtual long QueryInterface(const void*, void**) { abort(); }
	virtual u32 AddRef() { abort(); }
	virtual u32 Release() { abort(); }
	virtual int CreateBuffer(const Desc* d, const Contents* c, Buffer** to)
	{
		if (!d->size) return *to = nullptr, -1; // as Direct3D does
		if (d->usage || d->access || d->misc || d->stride) abort();
		*to = new Buffer;
		(*to)->use = d->bind, (*to)->number = u32(the_models.made.size()), (*to)->bytes.assign((const u8*)c->data, (const u8*)c->data + d->size);
		the_models.made.push_back(*to), ++the_models.buffers;
		return 0;
	}
} inline the_card;

inline std::vector<Element> format_of(const void* f)
{
	std::vector<Element> all;
	for (const Element* e = (const Element*)f;; ++e) { all.push_back(*e); if (e->stream == 0xFF) return all; }
}
inline ::Shader* new_shader(LPCSTR name, LPCSTR textures, int skinning, int level, bool hud)
{
	Shader s;
	s.name = name ? name : "", s.textures = textures ? textures : "", s.skinning = skinning, s.level = level, s.hud = hud;
	for (Shader* o : the_models.all_shaders) // one for all that want the same
		if (o->count && o->name == s.name && o->textures == s.textures && o->skinning == skinning && o->level == level && o->hud == hud) return ++o->count, (::Shader*)o;
	s.pins = 0, s.marks[0] = s.marks[1] = false, s.number = u32(the_models.all_shaders.size());
	the_models.all_shaders.push_back(new Shader(s)), ++the_models.shaders;
	the_models.shader_made(the_models.all_shaders.back());
	return (::Shader*)the_models.all_shaders.back();
}

template <class V, class I, class F> SGeometry* geometry(F* format, V* vertices, I* indices)
{
	if (the_models.own_geometry) return the_models.own_geometry();
	auto* g = new Geometry{the_models.declaration, (Buffer*)vertices, (Buffer*)indices};
	g->format = format_of(format), g->stride = stride(g->format);
	++the_models.geometries;
	return (SGeometry*)g;
}
inline void begin()
{
	static const XrRsModelHost host = {
		[](u32 kind) { return the_models.make(kind); },
		[](IRenderVisual* v) { the_models.remove(v); },
		[] { return the_models.in_hand; },
		[](LPCSTR name, LPCSTR textures, int skinning, bool hud) { return new_shader(name, textures, skinning, -1, hud); },
		[](u32 number) { return the_models.level_shader ? (::Shader*)the_models.level_shader(number) : new_shader(nullptr, nullptr, -1, int(number), false); },
		[](::Shader* s) { auto* t = (Shader*)s; if (--t->count < 0) abort(); if (!t->count) --the_models.shaders; },
		[](::Shader* s) { ++((Shader*)s)->pins; },
		&geometry,
		[](SGeometry* g) { if (!the_models.own_geometry) delete (Geometry*)g, --the_models.geometries; },
		[](u32 fvf, D3DVERTEXELEMENT9* to) { const auto f = from_fvf(fvf); memcpy((void*)to, f.data(), f.size() * 8); },
		[]() -> void* { return &the_card; },
		[](bool positions) -> const XrRsGeometry* { return the_models.level_geometry ? the_models.level_geometry(positions) : the_models.level[positions]; },
		[](::Shader* s, u32 which, bool on) { ((Shader*)s)->marks[which] = on; },
		[](LPCSTR name, void* to, void (*read)(void*, const void*, u32))
		{
			if (the_models.file) return the_models.file(name, [&](const void* data, u32 size) { read(to, data, size); });
			const auto f = the_models.files.find(name);
			if (f == the_models.files.end()) return false;
			read(to, f->second.data(), u32(f->second.size()));
			return true;
		},
		[](IRenderVisual* v) { the_models.know(v); },
		[](const void* text, u32 size) -> void* { auto* s = new std::string((const char*)text, size); ++the_models.settings_alive, the_models.settings(*s); return s; },
		[](void* s) { if (s) --the_models.settings_alive, delete (std::string*)s; },
		[] { ++the_models.locks; return new xrCriticalSection; },
		[](xrCriticalSection* lock) { --the_models.locks, delete lock; },
		[](xrCriticalSection* lock) { lock->Enter(); },
		[](xrCriticalSection* lock) { lock->Leave(); },
		[](IUpdateTracksCallback* game, float seconds, IKinematicsAnimated* K) { return the_models.instead(game, seconds, K); },
		[](IBlendDestroyCallback* game, CBlend* blend) { the_models.ended(game, blend); },
		[] { return (CRandom*)&the_models.random; },
		[] { return the_models.now; },
		[] { return the_models.hands; },
		[] { return the_models.drawing; },
	};
	xr_rs_models_begin(host);
}

// A copy starts with bone 0 as its root, as it always did. This is what the file says: the bone without a parent.
inline u16 root_in_file(LPCSTR model)
{
	struct Wanted { std::string name; int root; } wanted = {model, -1};
	xr_rs_pool_list(true, &wanted, [](void* ctx, LPCSTR name, IRenderVisual* V, u32)
	{
		Wanted& w = *(Wanted*)ctx;
		if (w.name == name) w.root = V->dcast_PKinematics()->LL_GetBoneRoot();
	});
	if (wanted.root < 0) printf("DIFFERS: no base model %s\n", model), exit(1);
	return u16(wanted.root);
}

// ---- the level
struct Level // its geometry: what a model says it has a part of
{
	struct Vertices { std::vector<Element> format; u32 count; Bytes bytes; }; // with the end of the format
	struct Levels { u32 reserved[4]; Bytes windows; };
	std::vector<Vertices> vertices;
	std::vector<Bytes> indices;
	std::vector<Levels> levels;
	Bytes file() const
	{
		Bytes v, i, l, all;
		number(v, u32(vertices.size())), number(i, u32(indices.size())), number(l, u32(levels.size()));
		for (auto& x : vertices) v.insert(v.end(), (u8*)x.format.data(), (u8*)(x.format.data() + x.format.size())), number(v, x.count), v.insert(v.end(), x.bytes.begin(), x.bytes.end());
		for (auto& x : indices) number(i, u32(x.size() / 2)), i.insert(i.end(), x.begin(), x.end());
		for (auto& x : levels) l.insert(l.end(), (u8*)x.reserved, (u8*)(x.reserved + 4)), number(l, u32(x.windows.size() / 8)), l.insert(l.end(), x.windows.begin(), x.windows.end());
		chunk(all, 9, v), chunk(all, 10, i), chunk(all, 11, l);
		return all;
	}
};
extern "C" XrRsGeometry* xr_rs_rig_geometry_load(const u8* file, size_t size, void* device, void (*say)(LPCSTR line));
extern "C" void xr_rs_rig_geometry_free(XrRsGeometry* geometry);
inline void set_level(const Level& level, bool positions)
{
	const Bytes file = level.file();
	xr_rs_rig_geometry_free(the_models.level[positions]);
	the_models.level[positions] = xr_rs_rig_geometry_load(file.data(), file.size(), &the_card, [](LPCSTR) {});
	if (!the_models.level[positions]) abort();
}
// Reads one model as if it was the second one of the level, after one that it may have as a part. Goes with
// xr_rs_level_models_unload
inline IRenderVisual* read(const Bytes& file, const Bytes& part)
{
	Bytes level;
	chunk(level, 0, part), chunk(level, 1, file);
	xr_rs_level_models_load(level.data(), u32(level.size()));
	return xr_rs_level_model(1);
}
// Rust ends the game when a file makes no sense: tried in another process.
template <class F> bool ends_the_game(const F& f)
{
	fflush(nullptr);
	const pid_t child = fork();
	if (!child) freopen("/dev/null", "w", stderr), f(), _exit(0);
	int status;
	waitpid(child, &status, 0);
	return status;
}
// ---- drawing: a graphics card that only notes what is drawn. For models without bones

struct Drawn { Buffer *vertices, *indices; u32 stride, vertex_count, index_count, first_index; int first_vertex; };
#define OTHER_4(n) virtual void other##n##0() { abort(); } virtual void other##n##1() { abort(); } virtual void other##n##2() { abort(); } virtual void other##n##3() { abort(); }
struct Context // as ID3D11DeviceContext
{
	OTHER_4(0) OTHER_4(1) OTHER_4(2)
	virtual void DrawIndexed(u32 count, u32 start, int base) { drawn.push_back({nullptr, nullptr, 0, 0, count, start, base}); }
	virtual void Draw(u32, u32) { abort(); }
	virtual void o14() { abort(); }
	virtual void o15() { abort(); }
	virtual void o16() { abort(); }
	virtual void IASetInputLayout(void*) { abort(); }
	virtual void IASetVertexBuffers(u32, u32, Buffer* const*, const u32*, const u32*) {}
	virtual void IASetIndexBuffer(Buffer*, u32, u32) {}
	OTHER_4(5)
	virtual void IASetPrimitiveTopology(u32) {}
	std::vector<Drawn> drawn;
};
} // namespace models
