// Random models with random files of motions, whole and damaged, loaded by the old C++ and as the game does it now. What the
// models can do then must be the same, or both must stop. Where the old C++ read or wrote what is not there, it must be
// without harm now, and said in the log.
//
//     ./motions_rig [scenes] [first seed]
//     ./motions_rig threads [rounds]
#include "side.h"
#include <deque>
#include "../animation/files.h"
extern "C" void xr_rs_motion_store_size(u32* files, u32* keys);
bool threads(u32 rounds); // threads.cpp

static u64 g_state;
static u32 rnd()
{
	g_state += 0x9E3779B97F4A7C15ull;
	u64 z = g_state;
	z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9ull;
	z = (z ^ (z >> 27)) * 0x94D049BB133111EBull;
	return u32((z ^ (z >> 31)) >> 32);
}
static u32 below(u32 n) { return rnd() % n; }
static float unit() { return float(rnd() >> 8) / 16777216.f; }

u32 crc32(const void* p, u32 len)
{
	u32 c = ~0u;
	for (u32 i = 0; i < len; ++i) { c ^= ((const u8*)p)[i]; for (int k = 0; k < 8; ++k) c = c >> 1 ^ (c & 1 ? 0xEDB88320 : 0); }
	return ~c;
}

typedef std::string Text;
template <class T> static void put(Text& b, T v) { b.append((const char*)&v, sizeof v); }
static void put_text(Text& b, const std::string& s) { b += s; b += '\0'; }
static void put_chunk(Text& b, u32 id, const Text& body) { put(b, id); put(b, u32(body.size())); b += body; }
static std::string name(u32 kinds)
{
	std::string s = below(30) ? std::string(1, "abcXYZ_"[below(7)]) + std::to_string(below(kinds)) : "";
	if (!below(40)) s += std::string(below(140), 'q'); // some do not fit
	return s;
}
static float number()
{
	switch (below(8))
	{
	case 0: { u32 r = rnd(); float f; memcpy(&f, &r, 4); return f; } // anything, NaN too
	case 1: return 0;
	case 2: return -unit();
	case 3: return 99 + unit() * 3; // around the largest
	default: return unit() * 20;
	}
}

static Text params(const std::vector<std::string>& bones, u32 motions)
{
	Text b;
	const u16 version = below(3) ? 4 : below(20) ? below(5) : 5;
	put(b, version);
	const u32 parts = below(20) ? 1 + below(5) : 6 + below(2);
	put(b, u16(parts));
	std::vector<u32> order(bones.size());
	for (u32 i = 0; i < order.size(); ++i) order[i] = i;
	for (u32 i = order.size(); i > 1; --i) std::swap(order[i - 1], order[below(i)]);
	const bool shifted = below(2); // the file has its bones in another order than the model
	u32 next = 0;
	for (u32 p = 0; p < parts; ++p)
	{
		put_text(b, name(5));
		const bool shout = !below(60); // names of bones are case-sensitive
		const u32 count = p + 1 == parts ? order.size() - next : below(order.size() - next + 1);
		put(b, u16(count));
		for (u32 i = 0; i < count; ++i, ++next)
		{
			put_text(b, shout ? "BONE_" + bones[order[next]].substr(5) : below(400) ? bones[order[next]] : name(3));
			put(b, u32(below(400) ? (shifted ? order[(next + 1) % order.size()] : order[next]) : below(order.size() + 1)));
		}
	}
	put(b, u16(motions));
	for (u32 i = 0; i < motions; ++i)
	{
		put_text(b, name(below(4) ? 1000 : 6)); // some names twice
		put(b, u32(below(4) ? below(64) : rnd()));
		put(b, u16(rnd()));
		put(b, u16(i));
		for (int k = 0; k < 4; ++k) put(b, number());
		if (version < 4) continue;
		const u32 marks = below(3) ? 0 : below(4);
		put(b, marks);
		for (u32 m = 0; m < marks; ++m)
		{
			b += name(9) + (below(4) ? "\r\n" : "\n");
			const u32 count = below(5);
			put(b, count);
			for (u32 k = 0; k < count * 2; ++k) put(b, number());
		}
	}
	return b;
}
static Text motion_list(u32 bones, u32 motions)
{
	Text b, first;
	put(first, motions);
	if (below(40)) put_chunk(b, 0, first);
	for (u32 i = 0; i < motions; ++i)
	{
		Text m;
		put_text(m, name(1000));
		const u32 count = 1 + below(below(4) ? 6 : 40);
		put(m, count);
		const bool same = !below(3); // the same keys again
		for (u32 k = 0; k < bones; ++k)
		{
			const u8 flags = below(8) | (below(50) ? 0 : 0x80);
			put(m, flags);
			auto keys = [&](u32 bytes, bool crc)
			{
				Text d;
				while (d.size() < bytes) d += char(same ? d.size() : rnd());
				if (crc) put(m, below(4) ? crc32(d.data(), bytes) : below(2) ? 7 : rnd());
				m += d;
			};
			if (flags & 2) keys(8, false); else keys(count * 8, true);
			if (flags & 1) { keys(count * (flags & 4 ? 6 : 3), true); for (int v = 0; v < 3; ++v) put(m, number()); }
			for (int v = 0; v < 3; ++v) put(m, number());
		}
		if (!below(100)) put_chunk(b, i + 1, Text("other")); // the same number twice
		put_chunk(b, i + 1, m);
		if (!below(100)) memset(&b[b.size() - m.size() - 4], 0, 4); // says it is empty
	}
	return b;
}


static u64 g_checks, g_differ, g_endings[3], g_unfit, g_harmless, g_marks;
static void expect(bool same, const char* what, const std::string& a = "", const std::string& b = "")
{
	++g_checks;
	if (same || ++g_differ > 10) return;
	size_t at = 0;
	while (at < a.size() && at < b.size() && a[at] == b[at]) ++at;
	at = at > 60 ? at - 60 : 0;
	printf("DIFFERS: %s\n  C++  %s\n  Rust %s\n", what, a.substr(at, 160).c_str(), b.substr(at, 160).c_str());
}

static void damage(Text& b)
{
	if (b.empty()) return;
	if (below(3)) for (u32 k = 1 + below(3); k; --k) b[below(below(2) ? std::min<u32>(b.size(), 40) : b.size())] = below(2) ? rnd() : below(5);
	else b.resize(below(b.size()));
}
// The chunks with motions, for models with these bones. damaged: of a hundred, how many are damaged
static Text motion_chunks(const Names& bones, u32 damaged)
{
	const u32 motions = below(12);
	Text p = params(bones, below(10) ? motions : below(12)), m = motion_list(bones.size(), motions), file;
	if (below(100) < damaged) damage(below(2) ? p : m);
	if (below(2)) put_chunk(file, 7, Text(below(20), 'x'));
	const bool has_motions = below(40), swapped = !below(4);
	if (swapped && has_motions) put_chunk(file, OGF_S_MOTIONS, m);
	if (below(100)) put_chunk(file, OGF_S_SMPARAMS, p);
	if (!swapped && has_motions) put_chunk(file, OGF_S_MOTIONS, m);
	return file;
}
static const Text zeros(16, '\0'); // after the end of every file

static void make(Bones& b, const Names& names)
{
	b.names = names;
	b.data.resize(names.size());
	for (size_t i = 0; i < names.size(); ++i) b.data[i].name = names[i].c_str(), b.list.push_back(&b.data[i]);
}
static void mix(Names& n) { for (size_t i = n.size(); i > 1; --i) std::swap(n[i - 1], n[below(i)]); }

// The motions of a model may be changed for all that share them, by the file beside a model, or by a script.
struct Living { void *plain, *engine; std::string name; };
static void compare(const std::vector<Living>& all, const std::vector<std::string>& names)
{
	for (auto& m : all)
	{
		const std::string x = plain_side.describe(m.plain, names), y = engine_side.describe(m.engine, names);
		expect(x == y, "what a model can do", x, y);
	}
}

static void one_scene(u32 n)
{
	u32 files_before, keys_before;
	xr_rs_motion_store_size(&files_before, &keys_before);
	Names bones;
	for (u32 i = 0, count = 1 + below(12); i < count; ++i) bones.push_back(below(200) || !i ? bone_name(i).insert(4, "_") : bones[0]);
	const u32 damaged = below(2) ? 0 : 60;
	const std::string folder = "s" + std::to_string(n) + "\\";
	std::vector<std::string> files; // without .omf
	FS.files.clear();
	CInifile::files.clear();
	const auto add = [&](const std::string& path) { FS.files[(below(4) ? "$game_meshes$" : "$level$") + path] = motion_chunks(bones, damaged) + zeros; };
	for (u32 i = 1 + below(4); i; --i) files.push_back(folder + (below(3) ? "a" : "many\\") + std::to_string(i) + (below(9) ? "" : "stalker_animation")), add(files.back() + ".omf");
	if (!below(4)) add("actors\\modded_stalker_animations\\more.omf");
	if (!below(4)) files.push_back(folder + "many\\*.omf");
	if (!below(50)) files.push_back(folder + "none"); // is not there

	std::vector<std::string> names;
	for (const char* c : {"a", "b", "c", "x", "y", "z", "_"}) for (int i = 0; i < 9; ++i) names.push_back(c + std::to_string(i));
	names.push_back(""), names.push_back("A1"), names.push_back("Legs");

	const bool all_hands = !below(8);
	plain_side.hands(all_hands), engine_side.hands(all_hands);
	std::deque<Bones> kinds;
	std::vector<Living> living;
	const auto forget = [&](size_t i) { plain_side.free(living[i].plain), engine_side.free(living[i].engine), living.erase(living.begin() + i); };
	for (u32 step = 2 + below(6); step; --step)
	{
		if (!below(4) && !living.empty()) forget(below(living.size()));
		if (!below(4))
		{
			plain_side.clean(), engine_side.clean();
			compare(living, names);
		}
		if (!below(3) && !living.empty()) // a script gives a motion other marks
		{
			std::vector<Mark> marks;
			for (u32 i = below(4); i; --i)
			{
				marks.push_back({name(9), {}});
				for (u32 k = below(4); k; --k) marks.back().list.push_back({number(), number()});
			}
			auto& m = living[below(living.size())];
			const u32 motion = below(12);
			plain_side.replace(m.plain, motion, marks), engine_side.replace(m.engine, motion, marks);
			compare(living, names);
			++g_marks;
		}
		// Another model of the same kind, or one that has its bones in another order, or not the same.
		Names own = bones;
		if (!below(3)) mix(own);
		if (!below(12)) own.pop_back(), own.push_back("tail");
		if (!below(12)) own.push_back("tail");
		if (own.size() > 1 && !below(12)) own.pop_back();
		kinds.emplace_back();
		make(kinds.back(), own);

		// The engine keeps one model of a name.
		std::string model;
		u32 number = below(3);
		const auto is_there = [&] { for (auto& m : living) if (m.name == model) return true; return false; };
		do model = folder + "model" + std::to_string(number++); while (is_there());
		if (!below(3)) // parts of the body in a file beside the model
		{
			CInifile::Sections s;
			for (u32 i = 0; i < 7; ++i)
			{
				if (below(4) == 0) continue;
				auto& part = s["part_" + std::to_string(i)];
				if (below(5)) part.Data.push_back({"partition_name", below(9) ? (std::string(below(3) ? "part" : "Part") + std::to_string(below(5))).c_str() : shared_str()});
				for (auto& b : own) if (!below(3)) part.Data.push_back({b.c_str(), ""});
				if (!below(9)) part.Data.push_back({"nothing", ""});
			}
			// The engine has the lines of a section sorted, and each name once.
			for (auto& part : s)
			{
				std::map<std::string, CInifile::Item> lines;
				for (auto& line : part.second.Data) lines[*line.first] = line;
				part.second.Data.clear();
				for (auto& line : lines) part.second.Data.push_back(line.second);
			}
			CInifile::files["$game_meshes$" + (all_hands ? "anomaly_weapons\\hands\\bone_parts.ltx" : model + ".ltx")] = s;
		}
		for (int i = 0; i < 5; ++i) names.push_back("part" + std::to_string(i));

		Text file;
		if (below(2)) put_chunk(file, 7, "what else there is");
		const u32 many = below(60) ? 1 + below(3) : below(2) ? 0 : 47 + below(3);
		const u32 way = below(5);
		if (way == 0)
		{
			file += motion_chunks(bones, damaged);
			FS.files["$" + model + ".ogf"]; // for finish
		}
		else if (way < 3)
		{
			Text list;
			for (u32 i = 0; i < many; ++i) list += (i ? "," : "") + files[below(files.size())];
			put_chunk(file, OGF_S_MOTION_REFS, list + '\0');
		}
		else
		{
			Text list;
			put(list, many);
			for (u32 i = 0; i < many; ++i) put_text(list, files[below(files.size())]);
			put_chunk(file, OGF_S_MOTION_REFS2, list);
		}
		file += zeros;

		Living m;
		m.name = model;
		g_messages.clear();
		const Ending x = plain_side.load(m.plain, model, file, kinds.back());
		const auto said_plain = g_messages;
		const std::string why = g_why;
		g_messages.clear();
		const Ending y = engine_side.load(m.engine, model, file, kinds.back());
		++g_endings[x];
		g_unfit += said_plain.size();
		if (x == OutOfBounds)
		{
			++g_harmless;
			const std::string what = "scene " + std::to_string(n) + ", ending " + std::to_string(y) + ", messages: " + std::to_string(g_messages.size());
			expect(y != OutOfBounds && (y == StoppedWithMessage || g_messages.size() > said_plain.size()), "damage without a word", why, what);
			if (y == Loaded) engine_side.describe(m.engine, names);
		}
		else
		{
			expect(x == y, "the end of loading", std::to_string(x), std::to_string(y) + (g_messages.empty() ? "" : g_messages.back()));
			// The old C++ says nothing about a file without motions.
			const auto none = [](const std::string& s) { return s.find("so it has none") != std::string::npos; };
			g_messages.erase(std::remove_if(g_messages.begin(), g_messages.end(), none), g_messages.end());
			expect(said_plain == g_messages, "messages", said_plain.empty() ? "" : said_plain.back(), g_messages.empty() ? "" : g_messages.back());
		}
		if (x == y && x == Loaded)
		{
			living.push_back(m);
			compare(living, names);
			continue;
		}
		if (y == Loaded) engine_side.free(m.engine);
		break; // the game is over
	}
	while (!living.empty()) forget(0);
	plain_side.finish(), engine_side.finish();
	u32 files_after, keys_after;
	xr_rs_motion_store_size(&files_after, &keys_after);
	expect(files_after == files_before && keys_after == keys_before, "files and keys left", "", std::to_string(files_after) + " " + std::to_string(keys_after));
}

static void questions_about_marks()
{
	Intervals marks;
	float t = unit() * 2 - 1;
	for (u32 i = below(6); i; --i)
	{
		const float from = t, to = from + (below(4) ? unit() : below(8) ? 0 : -unit());
		marks.push_back({from, to});
		t = below(5) ? to + unit() * 0.5f : below(2) ? from : number();
	}
	for (int i = 0; i < 20; ++i)
	{
		auto time = [&] { return marks.empty() || below(2) ? unit() * 5 - 1 : below(20) ? (&marks[below(marks.size())].first)[below(2)] : number(); };
		float t0 = time(), t1 = time();
		if (!(t0 <= t1)) std::swap(t0, t1);
		if (t0 <= t1) expect(plain_side.between(marks, t0, t1) == engine_side.between(marks, t0, t1), "is_mark_between");
	}
}

int main(int argc, char** argv)
{
	if (argc > 1 && !strcmp(argv[1], "threads")) return !threads(argc > 2 ? atoi(argv[2]) : 300);
	const u32 scenes = argc > 1 ? atoi(argv[1]) : 1000, seed = argc > 2 ? atoi(argv[2]) : 1;
	for (u32 n = 0; n < scenes; ++n)
	{
		g_state = (u64(seed) << 32) + n;
		one_scene(n);
		questions_about_marks();
	}
	printf("%llu comparisons, %llu differ; models: %llu loaded, %llu stop the game, %llu read what is not there in the old C++; %llu files left out, %llu motions with other marks\n",
	       g_checks, g_differ, g_endings[Loaded], g_endings[StoppedWithMessage], g_harmless, g_unfit, g_marks);
	const bool together = threads(20);
	return g_differ || !together || !g_endings[Loaded] || !g_endings[StoppedWithMessage] || !g_harmless || !g_unfit;
}
