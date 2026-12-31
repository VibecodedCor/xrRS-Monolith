// What files with models are made of, for rigs that write some
#pragma once
#include <string>
#include <vector>

namespace models
{
typedef std::vector<u8> Bytes;
struct Element { u16 stream, offset; u8 type, method, usage, index; }; // D3DVERTEXELEMENT9
inline void number(Bytes& to, u32 x) { to.insert(to.end(), (u8*)&x, (u8*)&x + 4); }
inline void number(Bytes& to, float x) { to.insert(to.end(), (u8*)&x, (u8*)&x + 4); }
inline void chunk(Bytes& to, u32 id, const Bytes& what) { number(to, id), number(to, u32(what.size())), to.insert(to.end(), what.begin(), what.end()); }
inline Bytes text(const std::string& s) { return Bytes(s.c_str(), s.c_str() + s.size() + 1); }

// The header of a model
struct Header
{
	u8 version = 4, kind; // MT_*
	u16 shader = 0; // of the level
	float box[6] = {}, sphere[4] = {};
	Bytes bytes() const { Bytes b((const u8*)this, (const u8*)(this + 1)); return b; }
};
static_assert(sizeof(Header) == 44);
// A level of detail: which of the indices it draws
struct Detail { u32 first_index; u16 triangles, vertices; };
// A part of a model with bones. verts: vertBoned1W to vertBoned4W, as many bones move one
inline Bytes skin(u32 links, const Bytes& verts, const std::vector<u16>& indices, const std::vector<Detail>& levels = {})
{
	static const u32 sizes[] = {60, 64, 70, 76};
	Header h;
	h.kind = levels.empty() ? 5 : 4;
	Bytes v, i, l, all;
	number(v, links), number(v, u32(verts.size() / sizes[links - 1])), v.insert(v.end(), verts.begin(), verts.end());
	number(i, u32(indices.size())), i.insert(i.end(), (const u8*)indices.data(), (const u8*)(indices.data() + indices.size()));
	chunk(all, 1, h.bytes()), chunk(all, 3, v), chunk(all, 4, i);
	if (levels.empty()) return all;
	for (u32 n = 0; n < 4; ++n) number(l, 0u);
	number(l, u32(levels.size())), l.insert(l.end(), (const u8*)levels.data(), (const u8*)(levels.data() + levels.size()));
	chunk(all, 6, l);
	return all;
}
// A model made of such parts, for the chunks that say what bones it has to follow
inline Bytes with_parts(const Header& h, const std::vector<Bytes>& parts)
{
	Bytes all, list;
	for (size_t i = 0; i < parts.size(); ++i) chunk(list, u32(i), parts[i]);
	chunk(all, 1, h.bytes()), chunk(all, 9, list);
	return all;
}
// A model with an empty list of parts
inline Bytes without_parts(const Header& h)
{
	Bytes all, list;
	number(list, 0u);
	chunk(all, 1, h.bytes()), chunk(all, 10, list);
	return all;
}
// Bytes of a vertex in the first stream. Only the types that models have
inline u32 stride(const std::vector<Element>& format)
{
	static const u32 sizes[] = {4, 8, 12, 16, 4, 4, 4, 8};
	u32 size = 0;
	for (const Element& e : format) if (!e.stream && e.type < 8) size = std::max(size, e.offset + sizes[e.type]);
	return size;
}
// As D3DXDeclaratorFromFVF does it, for what models have: place, then normal, colour, places on textures
inline std::vector<Element> from_fvf(u32 fvf)
{
	std::vector<Element> all = {{0, 0, 2, 0, 0, 0}};
	u16 at = 12;
	const auto add = [&](u8 type, u8 usage, u8 index, u16 size) { all.push_back({0, at, type, 0, usage, index}), at += size; };
	if (fvf & 0x10) add(2, 3, 0, 12);
	if (fvf & 0x40) add(4, 10, 0, 4);
	for (u32 i = 0; i < (fvf >> 8 & 0xF); ++i) add(1, 5, u8(i), 8);
	all.push_back({0xFF, 0, 17, 0, 0, 0});
	return all;
}
}
