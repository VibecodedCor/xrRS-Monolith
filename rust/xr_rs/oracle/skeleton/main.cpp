// Writes files with bones, reads them with both sides, hides and shows bones, copies poses, and compares everything.
//   skeleton_rig <models> <seed> [threads]
#include "scene.h"
#include <random>

DeviceStub Device; // of the maths headers
Fmatrix Fidentity = Fmatrix().identity();

#include "FS_impl.h"
#include "_reader.inc"
#include "reader_more.inc"
#include "bone.inc"
void _compressLZ(u8** dest, unsigned* dest_sz, void* src, unsigned src_sz); // pack.cpp

static std::mt19937 g_random;
static u32 below(u32 n) { return g_random() % n; }
static float unit() { return float(g_random() >> 8) / float(1 << 24); }
static float between(float a, float b) { return a + (b - a) * unit(); }

typedef std::vector<u8> Bytes;
static void add(Bytes& to, u32 x) { to.insert(to.end(), (u8*)&x, (u8*)&x + 4); }
static void add(Bytes& to, float x) { add(to, *(u32*)&x); }
static void add(Bytes& to, const std::string& s) { to.insert(to.end(), s.c_str(), s.c_str() + s.size() + 1); }
static void floats(Bytes& to, u32 count, float r) { for (u32 i = 0; i < count; ++i) add(to, below(12) ? between(-r, r) : 0.f); }

struct Chunk { u32 id; Bytes data; bool packed; };
static Bytes join(std::vector<Chunk> chunks)
{
	std::shuffle(chunks.begin(), chunks.end(), g_random);
	Bytes file;
	for (Chunk& c : chunks)
	{
		if (c.packed)
		{
			u8* packed;
			unsigned size;
			_compressLZ(&packed, &size, c.data.data(), unsigned(c.data.size()));
			c.data.assign(packed, packed + size);
			free(packed);
		}
		add(file, c.id | (c.packed ? 0x80000000 : 0));
		add(file, u32(c.data.size()));
		file.insert(file.end(), c.data.begin(), c.data.end());
	}
	return file;
}

static std::vector<std::string> g_names; // of all models so far, so that some have the same
static std::string some_name()
{
	if (!g_names.empty() && below(3)) return g_names[below(u32(g_names.size()))];
	std::string s;
	for (u32 n = 1 + below(below(20) ? 12 : 250); n; --n) s += below(200) ? "abcdeABCDE_01"[below(13)] : char(200 + below(50));
	g_names.push_back(s);
	return s;
}
static std::string lower(std::string s)
{
	for (char& c : s) if (c >= 'A' && c <= 'Z') c += 32;
	return s;
}
static std::string other_case(std::string s)
{
	if (!below(4)) for (char& c : s) if (c >= 'a' && c <= 'z' && below(2)) c -= 32;
	return s;
}

static u64 g_read, g_stopped, g_past, g_large, g_torn, g_branches;
static ModelData make_model(u32 kind)
{
	const u32 count = below(30) ? 1 + below(below(3) ? 12 : 64) : 65 + below(3);
	std::vector<std::string> names;
	std::set<std::string> used;
	while (names.size() < count)
	{
		std::string s = some_name();
		const bool fresh = used.insert(lower(s)).second;
		if (fresh || !below(40)) names.push_back(s);
	}
	// A tree, its bones in any order
	std::vector<u32> order(count);
	for (u32 i = 0; i < count; ++i) order[i] = i;
	if (below(2)) std::shuffle(order.begin(), order.end(), g_random);
	std::vector<int> parent(count, -1);
	for (u32 i = 1; i < count; ++i) parent[order[i]] = order[below(3) ? below(i) : i - 1];
	Bytes bones, joints;
	const bool too_many = !below(100);
	add(bones, too_many ? count + 1 : count);
	const bool breaks = !below(3);
	const u32 version = below(6) ? 1 : 0;
	for (u32 i = 0; i < count; ++i)
	{
		add(bones, other_case(names[i]));
		std::string p = parent[i] < 0 ? "" : other_case(names[parent[i]]);
		if (!below(3000)) p = below(2) ? "" : "nobody"; // two roots, or one that is not there
		if (!below(6000)) p = names[below(count)]; // perhaps a circle
		add(bones, p);
		floats(bones, 15, 2);

		add(joints, version | (below(4) ? 0 : 0x10000)); // only the lower half counts
		add(joints, below(5) ? "materials\\" + std::string(1, char('A' + below(4))) : "");
		add(joints, u32(below(4) | below(16) << 16));
		floats(joints, 15 + 4 + 8, 1);
		add(joints, u32(below(6)));
		floats(joints, 14, 3);
		add(joints, u32(breaks && !below(4) ? 1 + 2 * below(2) : 2 * below(2)));
		floats(joints, 2 + version, 100);
		floats(joints, 3, 3.2f), floats(joints, 3, 1); // turned, moved
		floats(joints, 1 + 3, 5);
	}
	std::vector<Chunk> chunks = {{OGF_S_BONE_NAMES, bones}, {OGF_S_IKDATA, joints}, {OGF_S_DESC, Bytes(below(20), 1)}};
	if (!below(5)) chunks.push_back({OGF_S_USERDATA, Bytes(below(9) + 1, 2)});
	if (!below(5)) chunks.push_back({OGF_S_LODS, Bytes({'l', 'o', 'd', '\r', '\n'})});
	if (kind == 1) chunks[1].packed = true;
	if (kind == 2) chunks.erase(chunks.begin() + below(2));
	if (kind == 3) chunks[below(2)].data.resize(below(300));
	ModelData m;
	m.file = join(chunks);
	if (kind == 4) m.file.resize(below(u32(m.file.size())));
	m.size = u32(m.file.size());
	m.file.resize(m.size + 4096); // zeros behind the end

	// Parts. For things that break, some that hold together: all bones between two that break.
	std::vector<int> piece(count, 0);
	const u32 parts = 1 + below(6);
	const bool whole = below(2);
	for (u32 p = 0; p < parts; ++p)
	{
		PartData part;
		const u32 one = below(count);
		for (u32 n = 1 + below(below(3) ? 6 : count); n; --n)
		{
			const u16 bone = u16(whole ? one : below(count));
			if (std::find(part.bones.begin(), part.bones.end(), bone) == part.bones.end()) part.bones.push_back(bone);
			std::vector<u16> faces;
			for (u32 k = below(40); k; --k) faces.push_back(u16(below(below(2) ? 65536 : 30)));
			if (below(2)) std::sort(faces.begin(), faces.end());
			part.faces.push_back({bone, faces});
		}
		part.faces.push_back({part.bones[0], {5}}); // never one without any
		m.parts.push_back(part);
	}
	return m;
}

static std::vector<Fmatrix> make_pose(u32 bones)
{
	std::vector<Fmatrix> pose(bones * 3);
	for (Fmatrix& m : pose)
	{
		m.setHPB(between(-3, 3), between(-3, 3), between(-3, 3));
		m.c.set(between(-2, 2), between(-2, 2), between(-2, 2));
		if (!below(100)) m._14 = m._24 = m._34 = 1;
	}
	return pose;
}

int main(int argc, char** argv)
{
	const int models = atoi(argv[1]);
	g_random.seed(atoi(argv[2]));
	_mm_setcsr(_mm_getcsr() | 0x8040); // as the engine's threads
	std::unique_ptr<Side> sides[2] = {std::unique_ptr<Side>(new_side_plain()), std::unique_ptr<Side>(new_side_engine())};
	if (argc > 3 && !strcmp(argv[3], "threads"))
	{
		ModelData m;
		do m = make_model(0);
		while (m.parts.size() < 4 || int(sides[1]->load(0, m)) <= 1);
		return !sides[1]->threads(models, atoi(argv[2]));
	}
	u64 checks = 0, differ = 0;
	int round = 0;
	const auto compare = [&](const char* what)
	{
		const auto &a = sides[0]->out, &b = sides[1]->out;
		checks += a.size();
		if (a != b && ++differ <= 10)
		{
			size_t k = 0;
			while (k < a.size() && k < b.size() && a[k] == b[k]) ++k;
			printf("DIFFERS: model %d, %s, %zu and %zu numbers, the first other one is number %zu, %08x and %08x\n", round, what, a.size(), b.size(), k, k < a.size() ? a[k] : 0, k < b.size() ? b[k] : 0);
		}
		for (auto& s : sides) s->out.clear();
	};
	for (; round < models; ++round)
	{
		u32 bones[2];
		const size_t messages = g_messages.size();
		const ModelData m[2] = {make_model(below(4) ? 0 : below(5)), make_model(below(10) ? 0 : below(5))};
		for (u32 which = 0; which < 2; ++which)
		{
			const u32 old = sides[0]->load(which, m[which]), now = sides[1]->load(which, m[which]);
			if (old == Side::Anything)
			{
				// Rust has read what there is, or found that the game has to stop. Nothing to compare it with.
				for (auto& s : sides) s->out.clear();
				bones[which] = 0, ++g_past;
				continue;
			}
			compare("load");
			bones[which] = now;
			(now ? g_read : g_stopped) += 1, g_large += now > 64;
		}
		for (size_t i = messages; i < g_messages.size(); ++i) g_torn += g_messages[i].find("Invalid breakable") != std::string::npos;
		g_messages.clear();
		for (u32 step = 0; step < 25; ++step)
		{
			const u32 which = below(2);
			if (!bones[which]) continue;
			const u32 bone = below(bones[which]);
			const char* what = "";
			switch (below(10))
			{
			case 0:
			{
				const std::string name = below(3) ? lower(g_names[below(u32(g_names.size()))]) : below(3) ? g_names[below(u32(g_names.size()))] : below(2) ? "" : "zzz";
				what = "name";
				for (auto& s : sides) s->name(which, name.c_str());
				break;
			}
			case 1:
			{
				const auto pose = make_pose(bones[which]);
				for (auto& s : sides) s->pose(which, pose);
				break;
			}
			case 2:
			case 3:
			{
				const int show = below(2) ? 0 : 1 + below(2), branch = below(3);
				const u32 the_bone = below(40) ? bone : bones[which]; // or none
				g_branches += branch != 0;
				what = "show";
				for (auto& s : sides) s->show(which, the_bone, show, branch);
				break;
			}
			case 4:
			{
				const u64 mask = below(6) ? u64(g_random()) << 32 | g_random() : u64(-1);
				what = "show only";
				for (auto& s : sides) s->show_only(which, mask);
				break;
			}
			case 5:
				what = "bind";
				for (auto& s : sides) s->bind(which, bone);
				break;
			case 6:
			{
				const u32 from = below(8) ? 1 - which : which;
				if (!bones[from]) break;
				what = "copy";
				for (auto& s : sides) s->copy(which, from);
				break;
			}
			case 7:
				what = "parts";
				for (auto& s : sides) s->parts(which);
				break;
			case 8:
				what = "bounds";
				for (auto& s : sides) s->bounds(which);
				break;
			default:
				if (below(4)) break;
				what = "depart";
				for (auto& s : sides) s->depart(which);
			}
			compare(what);
		}
		for (auto& s : sides) s->unload(), s->out.clear();
	}
	printf("%llu comparisons, %llu differ; %llu models read, %llu of them with more than 64 bones, %llu stopped, %llu read past their end by the C++; %llu that would tear, %llu branches\n", checks, differ, g_read, g_large, g_stopped, g_past, g_torn, g_branches);
	return differ || !g_large || !g_stopped || !g_past || !g_torn;
}
