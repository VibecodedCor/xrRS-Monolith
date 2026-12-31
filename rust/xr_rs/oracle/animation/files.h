// Files of the engine made in memory: bones, and motions for them. For the rigs of animation, bones, motion_play,
// motion_files and skin.
#pragma once
#include <string>
#include <vector>

// What the files of the engine are made of
struct Bytes : std::vector<u8>
{
	void add(const void* p, size_t n) { insert(end(), (const u8*)p, (const u8*)p + n); }
	void number(u32 x) { add(&x, 4); }
	void half(u16 x) { add(&x, 2); }
	void text(const std::string& s) { add(s.c_str(), s.size() + 1); }
	void chunk(u32 id, const Bytes& what) { number(id), number(u32(what.size())), add(what.data(), what.size()); }
};

typedef std::vector<std::string> Names;
inline std::string bone_name(size_t i) { return "bone" + std::to_string(i); }

// Bones that hang together like this, the first without a parent. Boxes: an Fobb for each, null if they have none.
// flags: what is special about each (SBoneShape::flags), null if nothing is. These are two chunks of a model.
inline Bytes bones_file(const Names& name, const std::vector<int>& parents, const void* boxes, const std::vector<u16>* flags = nullptr)
{
	Bytes names, joints, file;
	names.number(u32(parents.size()));
	const float one[4] = {1, 1, 1, 1};
	const u8 nothing[46 * 4] = {};
	for (size_t i = 0; i < parents.size(); ++i)
	{
		names.text(name[i]);
		names.text(i ? name[parents[i]] : "");
		names.add(boxes ? (const u8*)boxes + i * 15 * 4 : nothing, 15 * 4);
		joints.number(0);
		joints.text("stone");
		joints.half(0), joints.half(flags ? (*flags)[i] : 0);
		joints.add(nothing, (27 + 18) * 4); // shape, joint
		joints.add(nothing, 6 * 4); // place
		joints.add(one, sizeof(one)); // mass
	}
	file.chunk(13, names), file.chunk(16, joints);
	return file;
}
// Those of a model with number i are called bone_name(i).
inline Bytes bones_file(const std::vector<int>& parents, const void* boxes)
{
	Names names;
	for (size_t i = 0; i < parents.size(); ++i) names.push_back(bone_name(i));
	return bones_file(names, parents, boxes);
}

// The keys of one motion of one bone. K: CMotion as the old C++ had it. Without keys: it stands still.
template <class K> void add_keys(Bytes& to, const K& m)
{
	const u32 count = m.get_count();
	const bool places = m.test_flag(1), turns = !m.test_flag(2), large = m.test_flag(4); // flTKeyPresent, flRKeyAbsent, flTKey16IsBit
	const u8 flags = u8(places | !turns << 1 | large << 2);
	const auto keys = [&](const auto* from, u32 number, u32 size, bool checksum)
	{
		Bytes all;
		if (from) all.add(from->value, number * size); else all.resize(number * size);
		u32 crc = 0;
		for (u8 b : all) crc = (crc ^ b) * 16777619;
		if (checksum) to.number(crc);
		to.add(all.data(), all.size());
	};
	to.add(&flags, 1);
	keys(m._keysR.p_, turns ? count : 1, 8, turns);
	if (places) keys(large ? m._keysT16.p_ : m._keysT8.p_, count, large ? 6 : 3, true), to.add(&m._sizeT, 12);
	to.add(&m._initT, 12);
}
// Motions of these bones, see bones_file. parts: which of them move together, by their places in the list. defs: what comes after
// the parts, or null. keys(motion, bone) is a CMotion. It may be a file of its own, or two chunks of a model.
template <class F> Bytes motions_file(const std::vector<u32>& bones, const std::vector<std::vector<u32>>& parts, const Bytes* defs, u32 count, F keys)
{
	Bytes params, motions, number, file;
	params.half(4), params.half(u16(parts.size())); // version
	for (size_t p = 0; p < parts.size(); ++p)
	{
		params.text("part" + std::to_string(p)), params.half(u16(parts[p].size()));
		for (u32 b : parts[p]) params.text(bone_name(bones[b])), params.number(b);
	}
	if (defs) params.add(defs->data(), defs->size()); else params.half(0);
	number.number(count);
	motions.chunk(0, number);
	for (u32 m = 0; m < count; ++m)
	{
		Bytes one;
		one.text("motion"), one.number(keys(m, bones[0]).get_count());
		for (u32 b : bones) add_keys(one, keys(m, b));
		motions.chunk(m + 1, one);
	}
	file.chunk(15, params), file.chunk(14, motions);
	return file;
}
